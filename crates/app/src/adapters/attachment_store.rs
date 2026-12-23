use std::io::Cursor;

use agent::{AgentError, AttachmentStore, ImageInput, ImageReference, MentionMedia, WorkspaceId};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageDecoder, ImageReader, Rgba, RgbaImage};
use types::CancellationToken;
use workspace::{Workspace, WorkspaceError, WorkspacePath, WorkspaceRoot, WriteMode, WriteOptions};

use crate::PortFuture;

pub(crate) const MAX_MENTION_BYTES: u64 = 100 * 1024 * 1024;
const ATTACHMENT_ROOT: &str = ".openflow/attachments";
const MAX_DECODED_IMAGE_BYTES: u64 = 512 * 1024 * 1024;
const SEND_JPEG_QUALITIES: [u8; 3] = [85, 75, 65];
const SEND_LONGEST_SIDES: [u32; 5] = [2048, 1536, 1024, 768, 512];

pub(crate) const fn attachment_root() -> &'static str {
    ATTACHMENT_ROOT
}

pub(crate) struct WorkspaceAttachmentStore {
    workspace: Workspace,
    workspace_id: WorkspaceId,
}

impl WorkspaceAttachmentStore {
    pub(crate) fn new(root: WorkspaceRoot, workspace_id: WorkspaceId) -> Self {
        Self {
            workspace: Workspace::new(root),
            workspace_id,
        }
    }

    async fn ensure_directory(&self, path: &str) -> Result<(), AgentError> {
        let path = WorkspacePath::parse(path).map_err(|_| AgentError::AttachmentPublishFailed)?;
        self.workspace
            .create_directory(&path)
            .await
            .map_err(|_| AgentError::AttachmentPublishFailed)
    }

    async fn store(
        &self,
        path: &WorkspacePath,
        bytes: &[u8],
        cancel: &CancellationToken,
    ) -> Result<(), AgentError> {
        store_content_addressed_with_cancel(&self.workspace, path, bytes, cancel).await
    }
}

pub(crate) async fn store_content_addressed(
    workspace: &Workspace,
    path: &WorkspacePath,
    bytes: &[u8],
) -> Result<(), AgentError> {
    store_content_addressed_with_cancel(workspace, path, bytes, &CancellationToken::new()).await
}

async fn store_content_addressed_with_cancel(
    workspace: &Workspace,
    path: &WorkspacePath,
    bytes: &[u8],
    cancel: &CancellationToken,
) -> Result<(), AgentError> {
    if cancel.is_cancelled() {
        return Err(AgentError::Cancelled);
    }
    match workspace
        .write_with_options(
            path,
            bytes,
            WriteMode::CreateNew,
            WriteOptions::default().owner_only(),
        )
        .await
    {
        Ok(_) => {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            Ok(())
        }
        Err(WorkspaceError::AlreadyExists) => {
            let content = workspace
                .read_limited(path, bytes.len() as u64, cancel)
                .await
                .map_err(|error| match error {
                    WorkspaceError::Cancelled => AgentError::Cancelled,
                    _ => AgentError::AttachmentPublishFailed,
                })?;
            let (existing, _) = content.into_parts();
            if existing == bytes {
                Ok(())
            } else {
                Err(AgentError::AttachmentPublishFailed)
            }
        }
        Err(WorkspaceError::Cancelled) => Err(AgentError::Cancelled),
        Err(_) => Err(AgentError::AttachmentPublishFailed),
    }
}

impl AttachmentStore for WorkspaceAttachmentStore {
    fn snapshot_media(
        &self,
        workspace: WorkspaceId,
        source: MentionMedia,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if workspace != self.workspace_id {
                return Err(AgentError::MentionInvalid);
            }
            if source.path.is_empty() {
                return Err(AgentError::MentionInvalid);
            }
            let source_path =
                WorkspacePath::parse(&source.path).map_err(|_| AgentError::MentionInvalid)?;
            let content = self
                .workspace
                .read_limited(&source_path, MAX_MENTION_BYTES, &cancel)
                .await
                .map_err(|error| match error {
                    WorkspaceError::Cancelled => AgentError::Cancelled,
                    _ => AgentError::MentionInvalid,
                })?;
            let (bytes, _) = content.into_parts();
            if bytes.is_empty() {
                return Err(AgentError::MentionInvalid);
            }
            let mime_type = if source.mime_type.is_empty() {
                infer_mime(&source.path).ok_or(AgentError::MentionInvalid)?
            } else {
                source.mime_type.to_ascii_lowercase()
            };
            let extension = extension_for(&mime_type).ok_or(AgentError::MentionInvalid)?;
            let hash = sha256_hex(&bytes);
            let target = format!("{ATTACHMENT_ROOT}/{hash}.{extension}");
            let target = WorkspacePath::parse(&target).map_err(|_| AgentError::MentionInvalid)?;
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            self.ensure_directory(ATTACHMENT_ROOT)
                .await
                .map_err(|_| AgentError::MentionInvalid)?;
            self.store(&target, &bytes, &cancel)
                .await
                .map_err(|error| match error {
                    AgentError::Cancelled => AgentError::Cancelled,
                    _ => AgentError::MentionInvalid,
                })?;
            Ok(MentionMedia::new(target.as_str(), mime_type))
        })
    }

    fn read(
        &self,
        workspace: WorkspaceId,
        reference: ImageReference,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if workspace != self.workspace_id {
                return Err(AgentError::AttachmentInvalid);
            }
            let path =
                WorkspacePath::parse(&reference.path).map_err(|_| AgentError::AttachmentInvalid)?;
            let (hash, extension) =
                attachment_path_parts(path.as_str()).ok_or(AgentError::AttachmentInvalid)?;
            let mime_type = reference.mime_type.to_ascii_lowercase();
            let expected_extension =
                extension_for(&mime_type).ok_or(AgentError::AttachmentInvalid)?;
            if canonical_extension(extension) != expected_extension {
                return Err(AgentError::AttachmentInvalid);
            }
            if reference.bytes > MAX_MENTION_BYTES {
                return Err(AgentError::AttachmentInvalid);
            }
            let limit = if reference.bytes != 0 {
                reference.bytes
            } else {
                MAX_MENTION_BYTES
            };
            let content = self
                .workspace
                .read_limited(&path, limit, &cancel)
                .await
                .map_err(|error| match error {
                    WorkspaceError::Cancelled => AgentError::Cancelled,
                    WorkspaceError::FileTooLarge => AgentError::AttachmentInvalid,
                    _ => AgentError::AttachmentReadFailed,
                })?;
            let (bytes, _) = content.into_parts();
            if reference.bytes != 0 && reference.bytes != bytes.len() as u64 {
                return Err(AgentError::AttachmentInvalid);
            }
            if sha256_hex(&bytes) != hash {
                return Err(AgentError::AttachmentInvalid);
            }
            Ok(bytes)
        })
    }

    fn publish(
        &self,
        workspace: WorkspaceId,
        image: ImageInput,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if workspace != self.workspace_id {
                return Err(AgentError::AttachmentInvalid);
            }
            if image.bytes.is_empty() || image.bytes.len() as u64 > MAX_MENTION_BYTES {
                return Err(AgentError::AttachmentInvalid);
            }
            let mut mime_type = image.mime_type.to_ascii_lowercase();
            if !mime_type.starts_with("image/") {
                return Err(AgentError::AttachmentInvalid);
            }
            let mut extension = extension_for(&mime_type).ok_or(AgentError::AttachmentInvalid)?;
            let mut bytes = image.bytes;
            if let Some(limit) = image.max_send_bytes
                && bytes.len() as u64 > limit
            {
                let (original, compressed) = tokio::task::spawn_blocking(move || {
                    let compressed = compress_to_send_limit(&bytes, limit);
                    (bytes, compressed)
                })
                .await
                .map_err(|_| AgentError::AttachmentPublishFailed)?;
                if let Some(compressed) = compressed {
                    bytes = compressed;
                    mime_type = "image/jpeg".to_owned();
                    extension = "jpg";
                } else {
                    bytes = original;
                }
            }
            let hash = sha256_hex(&bytes);
            let relative = format!("{ATTACHMENT_ROOT}/{hash}.{extension}");
            let path =
                WorkspacePath::parse(&relative).map_err(|_| AgentError::AttachmentPublishFailed)?;
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            self.ensure_directory(ATTACHMENT_ROOT).await?;
            self.store(&path, &bytes, &cancel).await?;
            Ok(ImageReference {
                id: image.id,
                path: relative.clone(),
                source_path: relative,
                mime_type,
                bytes: bytes.len() as u64,
                note: None,
            })
        })
    }
}

fn compress_to_send_limit(bytes: &[u8], limit: u64) -> Option<Vec<u8>> {
    let source = decode_opaque(bytes)?;
    encode_jpeg_within(&source, limit).or_else(|| {
        let longest_side = source.width().max(source.height());
        SEND_LONGEST_SIDES
            .into_iter()
            .filter(|side| *side < longest_side)
            .find_map(|side| {
                encode_jpeg_within(&source.resize(side, side, FilterType::Triangle), limit)
            })
    })
}

fn decode_opaque(bytes: &[u8]) -> Option<DynamicImage> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    if decoder.total_bytes() > MAX_DECODED_IMAGE_BYTES {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut decoded = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        decoded.apply_orientation(orientation);
    }
    if decoded.color().has_alpha() {
        let mut background =
            RgbaImage::from_pixel(decoded.width(), decoded.height(), Rgba([255; 4]));
        imageops::overlay(&mut background, &decoded.to_rgba8(), 0, 0);
        decoded = DynamicImage::ImageRgba8(background);
    }
    Some(DynamicImage::ImageRgb8(decoded.into_rgb8()))
}

fn encode_jpeg_within(source: &DynamicImage, limit: u64) -> Option<Vec<u8>> {
    SEND_JPEG_QUALITIES.into_iter().find_map(|quality| {
        let mut encoded = Vec::new();
        source
            .write_with_encoder(JpegEncoder::new_with_quality(&mut encoded, quality))
            .ok()?;
        (encoded.len() as u64 <= limit).then_some(encoded)
    })
}

fn attachment_path_parts(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix(ATTACHMENT_ROOT)?.strip_prefix('/')?;
    if rest.contains('/') {
        return None;
    }
    let (stem, extension) = rest.rsplit_once('.')?;
    if stem.len() != 64 || !stem.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    if extension.is_empty() || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    Some((stem, extension))
}

fn canonical_extension(extension: &str) -> &str {
    match extension {
        "jpeg" => "jpg",
        "tif" => "tiff",
        _ => extension,
    }
}

fn extension_for(mime_type: &str) -> Option<&'static str> {
    match mime_type {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/avif" => Some("avif"),
        "image/bmp" => Some("bmp"),
        "image/tiff" => Some("tiff"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/quicktime" => Some("mov"),
        "video/ogg" => Some("ogv"),
        "audio/mpeg" => Some("mp3"),
        "audio/wav" => Some("wav"),
        "audio/ogg" => Some("ogg"),
        "audio/webm" => Some("weba"),
        "audio/flac" => Some("flac"),
        "audio/aac" => Some("aac"),
        "audio/mp4" => Some("m4a"),
        "audio/opus" => Some("opus"),
        "audio/pcm" => Some("pcm"),
        _ => None,
    }
}

fn infer_mime(path: &str) -> Option<String> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    let mime_type = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "tiff" | "tif" => "image/tiff",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "weba" => "audio/webm",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "opus" => "audio/opus",
        "pcm" => "audio/pcm",
        _ => return None,
    };
    Some(mime_type.to_owned())
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    const INITIAL: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const ROUND: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state = INITIAL;
    let bit_length = (bytes.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(bytes.len() + 72);
    padded.extend_from_slice(bytes);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut words = [0u32; 64];
        for (word, quad) in words.iter_mut().take(16).zip(chunk.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*quad);
        }
        for index in 16..64 {
            let first = words[index - 15];
            let second = words[index - 2];
            let small_zero = first.rotate_right(7) ^ first.rotate_right(18) ^ (first >> 3);
            let small_one = second.rotate_right(17) ^ second.rotate_right(19) ^ (second >> 10);
            words[index] = words[index - 16]
                .wrapping_add(small_zero)
                .wrapping_add(words[index - 7])
                .wrapping_add(small_one);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let big_one = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let first = h
                .wrapping_add(big_one)
                .wrapping_add(choose)
                .wrapping_add(ROUND[index])
                .wrapping_add(words[index]);
            let big_zero = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let second = big_zero.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(first);
            d = c;
            c = b;
            b = a;
            a = first.wrapping_add(second);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    sha256(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbImage};

    fn encode_png(source: DynamicImage) -> Vec<u8> {
        let mut encoded = Cursor::new(Vec::new());
        source
            .write_to(&mut encoded, ImageFormat::Png)
            .expect("encode png");
        encoded.into_inner()
    }

    fn noise_png(width: u32, height: u32) -> Vec<u8> {
        let mut state = 0x1234_5678u32;
        let source = RgbImage::from_fn(width, height, |_, _| {
            image::Rgb(std::array::from_fn(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            }))
        });
        encode_png(DynamicImage::ImageRgb8(source))
    }

    async fn publish_png(bytes: Vec<u8>, limit: u64) -> (ImageReference, Vec<u8>) {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open(directory.path())
            .await
            .expect("workspace root");
        let workspace = WorkspaceId::new();
        let store = WorkspaceAttachmentStore::new(root, workspace.clone());
        let reference = store
            .publish(
                workspace.clone(),
                ImageInput {
                    id: "image".to_owned(),
                    bytes,
                    mime_type: "image/png".to_owned(),
                    max_send_bytes: Some(limit),
                },
                CancellationToken::new(),
            )
            .await
            .expect("publish");
        let stored = store
            .read(workspace, reference.clone(), CancellationToken::new())
            .await
            .expect("read");
        (reference, stored)
    }

    #[tokio::test]
    async fn publish_compresses_images_over_the_send_limit() {
        let original = noise_png(1200, 600);
        let limit = 200_000;
        assert!(original.len() as u64 > limit);
        let (reference, stored) = publish_png(original, limit).await;
        assert_eq!(reference.mime_type, "image/jpeg");
        assert_eq!(
            reference.path,
            format!("{ATTACHMENT_ROOT}/{}.jpg", sha256_hex(&stored))
        );
        assert_eq!(reference.bytes, stored.len() as u64);
        assert!(reference.bytes <= limit);
        assert_eq!(
            image::guess_format(&stored).expect("format"),
            ImageFormat::Jpeg
        );
        let decoded = image::load_from_memory(&stored).expect("decode");
        assert_eq!(decoded.width(), decoded.height() * 2);
    }

    #[tokio::test]
    async fn publish_keeps_images_within_the_send_limit_or_impossible_to_shrink() {
        let original = noise_png(32, 32);
        for limit in [original.len() as u64, 1] {
            let (reference, stored) = publish_png(original.clone(), limit).await;
            assert_eq!(reference.mime_type, "image/png");
            assert_eq!(stored, original);
        }
    }

    #[test]
    fn compression_flattens_transparency_onto_white() {
        let source = encode_png(DynamicImage::ImageRgba8(RgbaImage::new(16, 16)));
        let compressed = compress_to_send_limit(&source, u64::MAX).expect("compressed");
        let decoded = image::load_from_memory(&compressed)
            .expect("decode")
            .into_rgb8();
        assert!(decoded.pixels().all(|pixel| pixel.0.iter().all(|channel| *channel > 250)));
    }

    #[test]
    fn audio_webm_extension_round_trips_through_infer_mime() {
        let ext = extension_for("audio/webm").expect("weba extension");
        assert_eq!(ext, "weba");
        assert_eq!(
            infer_mime(&format!("sample.{ext}")).as_deref(),
            Some("audio/webm")
        );
    }
}
