use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicU8;
use std::sync::atomic::{AtomicBool, Ordering};

use app::{
    AppError, ClipboardAccess, ConfirmationRequest, Dialogs, FileManager, Notification,
    Notifications, PlatformPorts, PortFuture, SaveTarget, UrlOpener,
};
use gpui_kit::SharedString;
#[cfg(target_os = "macos")]
use objc2::{AnyThread, MainThreadMarker};
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSApplication, NSImage};
#[cfg(target_os = "macos")]
use objc2_foundation::NSData;
use rfd::{AsyncFileDialog, AsyncMessageDialog, MessageButtons, MessageDialogResult};
use theme::ResolvedMode;

pub struct UiPortBridge {
    focused: AtomicBool,
    notifications_enabled: AtomicBool,
}

impl UiPortBridge {
    pub fn new() -> (Self, PlatformPortReceiver) {
        (
            Self {
                focused: AtomicBool::new(true),
                notifications_enabled: AtomicBool::new(true),
            },
            PlatformPortReceiver,
        )
    }

    pub fn set_window_focused(&self, focused: bool) {
        self.focused.store(focused, Ordering::Relaxed);
    }

    pub fn set_notifications_enabled(&self, enabled: bool) {
        self.notifications_enabled.store(enabled, Ordering::Relaxed);
    }
}

pub struct PlatformPortReceiver;

#[cfg(target_os = "macos")]
static APPLIED_APPLICATION_ICON_MODE: AtomicU8 = AtomicU8::new(0);

#[cfg(any(target_os = "macos", test))]
fn application_icon_mode_code(mode: ResolvedMode) -> u8 {
    match mode {
        ResolvedMode::Light => 1,
        ResolvedMode::Dark => 2,
    }
}

#[cfg(any(target_os = "macos", test))]
fn application_icon_mode_needs_update(last_applied: u8, mode: ResolvedMode) -> bool {
    last_applied != application_icon_mode_code(mode)
}

#[cfg(target_os = "macos")]
pub(crate) fn set_application_icon_for_mode(mode: ResolvedMode) {
    let Some(marker) = MainThreadMarker::new() else {
        logging::warn!("application icon must be set on the main thread");
        return;
    };
    if !application_icon_mode_needs_update(
        APPLIED_APPLICATION_ICON_MODE.load(Ordering::Relaxed),
        mode,
    ) {
        return;
    }
    let data = NSData::with_bytes(crate::assets::application_icon_png_for_mode(mode));
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        logging::warn!("application icon could not be decoded");
        return;
    };
    let application = NSApplication::sharedApplication(marker);
    unsafe { application.setApplicationIconImage(Some(&image)) };
    APPLIED_APPLICATION_ICON_MODE.store(application_icon_mode_code(mode), Ordering::Relaxed);
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn set_application_icon_for_mode(_mode: ResolvedMode) {}

pub fn build_platform_ports(bridge: Arc<UiPortBridge>) -> PlatformPorts {
    PlatformPorts::default()
        .with_dialogs(Arc::new(DesktopDialogs {
            _bridge: Arc::clone(&bridge),
        }))
        .with_file_manager(Arc::new(DesktopFileManager))
        .with_url_opener(Arc::new(DesktopUrlOpener))
        .with_notifications(Arc::new(DesktopNotifications {
            bridge: Arc::clone(&bridge),
        }))
        .with_clipboard(Arc::new(DesktopClipboard))
}

pub struct DesktopDialogs {
    _bridge: Arc<UiPortBridge>,
}

#[expect(
    clippy::disallowed_types,
    reason = "The platform dialogs are the single owner of rfd; every other module reaches system dialogs through the Dialogs port."
)]
impl Dialogs for DesktopDialogs {
    fn select_directory(&self) -> PortFuture<'_, Option<PathBuf>> {
        Box::pin(async {
            AsyncFileDialog::new()
                .pick_folder()
                .await
                .map(|handle| handle.path().to_path_buf())
        })
    }

    fn select_file(&self) -> PortFuture<'_, Option<PathBuf>> {
        Box::pin(async {
            AsyncFileDialog::new()
                .pick_file()
                .await
                .map(|handle| handle.path().to_path_buf())
        })
    }

    fn select_files(&self) -> PortFuture<'_, Option<Vec<PathBuf>>> {
        Box::pin(DesktopDialogs::select_files(self))
    }

    fn select_save_file(&self, file_name: String) -> PortFuture<'_, Option<SaveTarget>> {
        Box::pin(async move {
            let dialog = AsyncFileDialog::new().set_file_name(&file_name);
            dialog
                .save_file()
                .await
                .map(|handle| SaveTarget::new(handle.path().to_path_buf()))
        })
    }

    fn confirm(&self, request: ConfirmationRequest) -> PortFuture<'_, bool> {
        Box::pin(async move {
            let title = crate::i18n::localize_code(request.code(), request.params());
            let result = AsyncMessageDialog::new()
                .set_title(title)
                .set_buttons(MessageButtons::OkCancel)
                .show()
                .await;
            matches!(result, MessageDialogResult::Ok)
        })
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "The platform dialogs are the single owner of rfd; every other module reaches system dialogs through the Dialogs port."
)]
impl DesktopDialogs {
    pub async fn select_files(&self) -> Option<Vec<PathBuf>> {
        AsyncFileDialog::new().pick_files().await.map(|handles| {
            handles
                .into_iter()
                .map(|handle| handle.path().to_path_buf())
                .collect()
        })
    }
}

pub struct DesktopFileManager;

impl FileManager for DesktopFileManager {
    fn open(&self, path: PathBuf) -> PortFuture<'_, Result<(), AppError>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                if !path.is_file() {
                    return Err(AppError::new(app::ErrorCode::from_static(
                        "workspace.not_found",
                    )));
                }
                let result = if cfg!(target_os = "macos") {
                    Command::new("open").arg(&path).status()
                } else if cfg!(target_os = "windows") {
                    let target = url::Url::from_file_path(&path).map_err(|_| {
                        AppError::new(app::ErrorCode::from_static("app.invalid_path"))
                    })?;
                    Command::new("rundll32.exe")
                        .arg("url.dll,FileProtocolHandler")
                        .arg(target.as_str())
                        .status()
                } else {
                    Command::new("xdg-open").arg(&path).status()
                };
                match result {
                    Ok(status) if status.success() => Ok(()),
                    Ok(_) => Err(AppError::new(app::ErrorCode::from_static(
                        "app.port_unavailable",
                    ))),
                    Err(error) => Err(AppError::builder(app::ErrorCode::from_static(
                        "app.port_unavailable",
                    ))
                    .source(error)
                    .build()),
                }
            })
            .await
            .map_err(|error| {
                AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                    .source(error)
                    .build()
            })?
        })
    }

    fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), AppError>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                if !path.exists() {
                    return Err(AppError::new(app::ErrorCode::from_static(
                        "workspace.not_found",
                    )));
                }
                let result = if cfg!(target_os = "macos") {
                    Command::new("open")
                        .arg("-R")
                        .arg(&path)
                        .status()
                        .map(|status| status.success())
                } else if cfg!(target_os = "windows") {
                    Command::new("explorer.exe")
                        .arg(format!("/select,{}", path.display()))
                        .spawn()
                        .map(|_| true)
                } else {
                    let parent = match path.parent() {
                        Some(parent) if !parent.as_os_str().is_empty() => parent,
                        _ => Path::new("."),
                    };
                    Command::new("xdg-open")
                        .arg(parent)
                        .status()
                        .map(|status| status.success())
                };
                match result {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(AppError::new(app::ErrorCode::from_static(
                        "app.port_unavailable",
                    ))),
                    Err(error) => Err(AppError::builder(app::ErrorCode::from_static(
                        "app.port_unavailable",
                    ))
                    .source(error)
                    .build()),
                }
            })
            .await
            .map_err(|error| {
                AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                    .source(error)
                    .build()
            })?
        })
    }
}

pub struct DesktopUrlOpener;

impl UrlOpener for DesktopUrlOpener {
    fn open(&self, url: String) -> PortFuture<'_, Result<(), AppError>> {
        Box::pin(async move {
            let parsed = url::Url::parse(&url)
                .map_err(|_| AppError::new(app::ErrorCode::from_static("app.invalid_url")))?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err(AppError::new(app::ErrorCode::from_static(
                    "app.invalid_url",
                )));
            }
            let normalized = parsed.to_string();
            tokio::task::spawn_blocking(move || {
                let result = if cfg!(target_os = "macos") {
                    Command::new("open").arg(&normalized).status()
                } else if cfg!(target_os = "windows") {
                    Command::new("rundll32.exe")
                        .arg("url.dll,FileProtocolHandler")
                        .arg(&normalized)
                        .status()
                } else {
                    Command::new("xdg-open").arg(&normalized).status()
                };
                match result {
                    Ok(status) if status.success() => Ok(()),
                    Ok(_) => Err(AppError::new(app::ErrorCode::from_static(
                        "app.port_unavailable",
                    ))),
                    Err(error) => Err(AppError::builder(app::ErrorCode::from_static(
                        "app.port_unavailable",
                    ))
                    .source(error)
                    .build()),
                }
            })
            .await
            .map_err(|error| {
                AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                    .source(error)
                    .build()
            })?
        })
    }
}

pub struct DesktopNotifications {
    bridge: Arc<UiPortBridge>,
}

impl Notifications for DesktopNotifications {
    fn notify(&self, notification: Notification) -> PortFuture<'_, Result<(), AppError>> {
        let enabled = self.bridge.notifications_enabled.load(Ordering::Relaxed);
        let focused = self.bridge.focused.load(Ordering::Relaxed);
        Box::pin(async move {
            if !enabled || focused {
                return Ok(());
            }
            logging::debug!(
                error.code = %notification.code(),
                "system notification requested"
            );
            Ok(())
        })
    }
}

pub struct DesktopClipboard;

impl ClipboardAccess for DesktopClipboard {
    fn read_text(&self) -> PortFuture<'_, Result<Option<String>, AppError>> {
        Box::pin(async {
            let output = tokio::task::spawn_blocking(|| {
                if cfg!(target_os = "macos") {
                    Command::new("pbpaste").output()
                } else if cfg!(target_os = "windows") {
                    Command::new("powershell")
                        .args(["-NoProfile", "-Command", "Get-Clipboard"])
                        .output()
                } else {
                    Command::new("xclip")
                        .args(["-selection", "clipboard", "-o"])
                        .output()
                }
            })
            .await;
            match output {
                Ok(Ok(output)) if output.status.success() => {
                    Ok(String::from_utf8(output.stdout).ok())
                }
                Ok(Ok(_)) | Ok(Err(_)) | Err(_) => Ok(None),
            }
        })
    }

    fn write_text(&self, text: String) -> PortFuture<'_, Result<(), AppError>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut command = if cfg!(target_os = "macos") {
                    Command::new("pbcopy")
                } else if cfg!(target_os = "windows") {
                    let mut command = Command::new("powershell");
                    command.args([
                        "-NoProfile",
                        "-Command",
                        "Set-Clipboard -Value ([Console]::In.ReadToEnd())",
                    ]);
                    command
                } else {
                    let mut command = Command::new("xclip");
                    command.args(["-selection", "clipboard"]);
                    command
                };
                use std::io::Write;
                let mut child = command
                    .stdin(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|error| {
                        AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                            .source(error)
                            .build()
                    })?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(text.as_bytes()).map_err(|error| {
                        AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                            .source(error)
                            .build()
                    })?;
                    stdin.flush().map_err(|error| {
                        AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                            .source(error)
                            .build()
                    })?;
                    drop(stdin);
                }
                let status = child.wait().map_err(|error| {
                    AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                        .source(error)
                        .build()
                })?;
                if !status.success() {
                    return Err(AppError::new(app::ErrorCode::from_static(
                        "app.port_unavailable",
                    )));
                }
                Ok(())
            })
            .await
            .map_err(|error| {
                AppError::builder(app::ErrorCode::from_static("app.port_unavailable"))
                    .source(error)
                    .build()
            })?
        })
    }
}

pub fn reveal_path(path: &Path) {
    let path = path.to_path_buf();
    if let Err(error) = std::thread::Builder::new()
        .name("openflow-reveal-path".to_owned())
        .spawn(move || {
            if !path.exists() {
                logging::warn!(kind = "reveal", "path does not exist");
                return;
            }
            let result = if cfg!(target_os = "macos") {
                Command::new("open")
                    .arg("-R")
                    .arg(&path)
                    .status()
                    .map(|status| status.success())
            } else if cfg!(target_os = "windows") {
                Command::new("explorer.exe")
                    .arg(format!("/select,{}", path.display()))
                    .spawn()
                    .map(|_| true)
            } else {
                let target = if path.is_dir() {
                    path.as_path()
                } else {
                    match path.parent() {
                        Some(parent) if !parent.as_os_str().is_empty() => parent,
                        _ => Path::new("."),
                    }
                };
                Command::new("xdg-open")
                    .arg(target)
                    .status()
                    .map(|status| status.success())
            };
            match result {
                Ok(true) => {}
                Ok(false) => {
                    logging::warn!(kind = "reveal", "file manager exited with failure");
                }
                Err(error) => {
                    logging::warn!(
                        kind = "reveal",
                        reason = ?error.kind(),
                        "failed to open file manager"
                    );
                }
            }
        })
    {
        logging::warn!(
            kind = "reveal",
            reason = ?error.kind(),
            "failed to spawn file manager thread"
        );
    }
}

pub fn notification_title(notification: &Notification) -> SharedString {
    SharedString::from(notification.code().to_owned())
}

pub fn enter_shortcut_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘↵"
    } else {
        "Ctrl+↵"
    }
}

#[cfg(test)]
mod tests {
    use super::{
        application_icon_mode_code, application_icon_mode_needs_update, enter_shortcut_label,
    };
    use theme::ResolvedMode;

    #[test]
    fn application_icon_updates_only_when_mode_changes() {
        let mut applied = 0;
        let light = application_icon_mode_code(ResolvedMode::Light);
        let dark = application_icon_mode_code(ResolvedMode::Dark);
        assert!(application_icon_mode_needs_update(
            applied,
            ResolvedMode::Light
        ));
        applied = light;
        assert!(!application_icon_mode_needs_update(
            applied,
            ResolvedMode::Light
        ));
        assert!(application_icon_mode_needs_update(
            applied,
            ResolvedMode::Dark
        ));
        applied = dark;
        assert!(!application_icon_mode_needs_update(
            applied,
            ResolvedMode::Dark
        ));
        assert!(application_icon_mode_needs_update(
            applied,
            ResolvedMode::Light
        ));
    }

    #[test]
    fn enter_shortcut_label_matches_the_current_platform() {
        let expected = if cfg!(target_os = "macos") {
            "⌘↵"
        } else {
            "Ctrl+↵"
        };
        assert_eq!(enter_shortcut_label(), expected);
    }
}
