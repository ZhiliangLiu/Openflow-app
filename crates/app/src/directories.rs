use std::path::PathBuf;

use super::*;

pub(super) fn project_lock_directory() -> Result<PathBuf, AppError> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| app_error("app.lock_directory_unavailable"))?;
    Ok(home.join("Library/Application Support/Openflow Locks/projects"))
}
