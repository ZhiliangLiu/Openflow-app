#![expect(
    deprecated,
    reason = "local socket halves expose the read and write timeouts"
)]

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc;

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::traits::{RecvHalf as _, SendHalf as _};
use interprocess::local_socket::{
    GenericNamespaced, Listener, ListenerOptions, Name, Stream as IpcStream,
};
use serde::{Deserialize, Serialize};

const MAX_MESSAGE_BYTES: usize = 16_384;
const ACK: &[u8] = b"ok\n";
const RECLAIM_SPIN_TIME: std::time::Duration = std::time::Duration::from_millis(250);
const MESSAGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub workspace: Option<PathBuf>,
    pub protocol_urls: Vec<String>,
}

pub struct SingleInstance {
    pub receiver: tokio::sync::mpsc::Receiver<LaunchRequest>,
}

pub fn acquire(args: &crate::cli::CliArgs) -> Result<Option<SingleInstance>, String> {
    let name = endpoint_name(args)?;
    let request = LaunchRequest {
        workspace: args.workspace.clone(),
        protocol_urls: args.protocol_urls.iter().take(20).cloned().collect(),
    };
    let payload = serde_json::to_vec(&request).map_err(|_| "request serialization failed")?;
    if payload.len() > MAX_MESSAGE_BYTES {
        return Err("launch request is too large".to_owned());
    }
    if forward(&name, &payload)? {
        return Ok(None);
    }
    let listener = match ListenerOptions::new()
        .name(name.clone())
        .reclaim_name(false)
        .create_sync()
    {
        Ok(listener) => listener,
        Err(_) => {
            if forward(&name, &payload)? {
                return Ok(None);
            }
            overwrite_stale_listener(name)?
        }
    };
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let (ready_tx, ready_rx) = mpsc::channel();
    std::thread::spawn(move || {
        if let Err(error) = ready_tx.send(()) {
            logging::warn!(reason = ?error, "single instance ready signal dropped");
        }
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            if !same_user(&stream) {
                continue;
            }
            let (mut recv, mut send) = stream.split();
            if recv.set_timeout(Some(MESSAGE_TIMEOUT)).is_err()
                || send.set_timeout(Some(MESSAGE_TIMEOUT)).is_err()
            {
                continue;
            }
            let Ok(payload) = read_message(&mut recv) else {
                continue;
            };
            let Ok(request) = serde_json::from_slice::<LaunchRequest>(&payload) else {
                continue;
            };
            if sender.blocking_send(request).is_err() {
                break;
            }
            if let Err(error) = send.write_all(ACK) {
                logging::warn!(reason = ?error, "single instance acknowledgement failed");
            }
            if let Err(error) = send.flush() {
                logging::warn!(reason = ?error, "single instance acknowledgement flush failed");
            }
        }
    });
    if ready_rx.recv_timeout(READY_TIMEOUT).is_err() {
        logging::warn!("single instance listener did not become ready");
    }
    Ok(Some(SingleInstance { receiver }))
}

fn overwrite_stale_listener(name: Name<'static>) -> Result<Listener, String> {
    ListenerOptions::new()
        .name(name)
        .reclaim_name(true)
        .try_overwrite(true)
        .max_spin_time(RECLAIM_SPIN_TIME)
        .create_sync()
        .map_err(|_| "another Openflow instance is starting".to_owned())
}

fn forward(name: &Name<'static>, payload: &[u8]) -> Result<bool, String> {
    let Ok(stream) = IpcStream::connect(name.clone()) else {
        return Ok(false);
    };
    let (mut recv, mut send) = stream.split();
    recv.set_timeout(Some(MESSAGE_TIMEOUT))
        .map_err(|_| "forward timeout setup failed")?;
    send.set_timeout(Some(MESSAGE_TIMEOUT))
        .map_err(|_| "forward timeout setup failed")?;
    write_message(&mut send, payload).map_err(|_| "forward failed")?;
    let mut ack = [0u8; 3];
    recv.read_exact(&mut ack)
        .map_err(|_| "running instance did not acknowledge")?;
    if ack != ACK {
        return Err("running instance rejected the request".to_owned());
    }
    Ok(true)
}

fn endpoint_name(args: &crate::cli::CliArgs) -> Result<Name<'static>, String> {
    let identity = args
        .data_dir
        .as_ref()
        .map(|path| path.display().to_string())
        .or_else(|| std::env::var("HOME").ok())
        .or_else(|| std::env::var("USERPROFILE").ok())
        .or_else(|| std::env::var("LOCALAPPDATA").ok())
        .unwrap_or_else(|| "openflow".to_owned());
    let digest = format!("{:016x}", fnv1a(identity.as_bytes()));
    format!("openflow-ui-{digest}")
        .to_ns_name::<GenericNamespaced>()
        .map_err(|_| "invalid single instance endpoint".to_owned())
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn write_message(stream: &mut impl Write, payload: &[u8]) -> std::io::Result<()> {
    if payload.len() > u32::MAX as usize {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "message too large",
        ));
    }
    stream.write_all(&(payload.len() as u32).to_be_bytes())?;
    stream.write_all(payload)?;
    stream.flush()
}

fn read_message(stream: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > MAX_MESSAGE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid message length",
        ));
    }
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload)?;
    Ok(payload)
}

#[cfg(unix)]
fn same_user(stream: &IpcStream) -> bool {
    let Ok(credentials) = stream.peer_creds() else {
        return false;
    };
    let Some(euid) = credentials.euid() else {
        return false;
    };
    euid == rustix::process::geteuid().as_raw()
}

#[cfg(not(unix))]
fn same_user(_stream: &IpcStream) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "windows")))]
    #[test]
    fn stale_socket_from_a_dead_listener_is_overwritten() -> Result<(), Box<dyn std::error::Error>>
    {
        let elapsed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
        let name = format!(
            "openflow-ui-stale-{}-{}",
            std::process::id(),
            elapsed.as_nanos()
        )
        .to_ns_name::<GenericNamespaced>()?;
        drop(
            ListenerOptions::new()
                .name(name.clone())
                .reclaim_name(false)
                .create_sync()?,
        );
        #[cfg(not(target_os = "linux"))]
        assert!(
            ListenerOptions::new()
                .name(name.clone())
                .reclaim_name(false)
                .create_sync()
                .is_err()
        );
        let listener = overwrite_stale_listener(name).map_err(std::io::Error::other)?;
        drop(listener);
        Ok(())
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn dropped_abstract_listener_name_is_immediately_reusable()
    -> Result<(), Box<dyn std::error::Error>> {
        let elapsed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
        let name = format!(
            "openflow-ui-reusable-{}-{}",
            std::process::id(),
            elapsed.as_nanos()
        )
        .to_ns_name::<GenericNamespaced>()?;
        drop(
            ListenerOptions::new()
                .name(name.clone())
                .reclaim_name(false)
                .create_sync()?,
        );
        let listener = ListenerOptions::new()
            .name(name.clone())
            .reclaim_name(false)
            .create_sync()?;
        drop(listener);
        let listener = ListenerOptions::new()
            .name(name)
            .reclaim_name(false)
            .create_sync()?;
        drop(listener);
        Ok(())
    }
}
