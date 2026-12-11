use std::path::{Path, PathBuf};

use types::{AppError, ErrorCode};

const UNAVAILABLE: &str = "app.lock_directory_unavailable";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Macos,
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Option<Self> {
        match std::env::consts::OS {
            "macos" => Some(Self::Macos),
            "windows" => Some(Self::Windows),
            "linux" => Some(Self::Linux),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct DirectoryEnvironment {
    pub(crate) platform: Option<Platform>,
    pub(crate) home: Option<PathBuf>,
    pub(crate) local_app_data: Option<PathBuf>,
    pub(crate) xdg_data_home: Option<PathBuf>,
    pub(crate) xdg_state_home: Option<PathBuf>,
}

impl DirectoryEnvironment {
    pub fn current() -> Self {
        Self {
            platform: Platform::current(),
            home: std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from),
            local_app_data: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
            xdg_state_home: std::env::var_os("XDG_STATE_HOME").map(PathBuf::from),
        }
    }
}

pub fn user_openflow_directory(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError> {
    Ok(absolute(&environment.home)?.join(".openflow"))
}

pub fn current_user_openflow_directory() -> Result<PathBuf, AppError> {
    user_openflow_directory(&DirectoryEnvironment::current())
}

pub fn lock_directory(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError> {
    match environment.platform {
        Some(Platform::Macos) => Ok(application_support(environment)?
            .join("Openflow Locks")
            .join("projects")),
        Some(Platform::Windows) => Ok(absolute(&environment.local_app_data)?
            .join("Openflow")
            .join("locks")
            .join("projects")),
        Some(Platform::Linux) => Ok(state_root(environment)?
            .join("openflow")
            .join("locks")
            .join("projects")),
        None => Err(unavailable()),
    }
}

pub fn startup_directory(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError> {
    match environment.platform {
        Some(Platform::Macos) => Ok(application_support(environment)?.join("Openflow Startup")),
        Some(Platform::Windows) => Ok(absolute(&environment.local_app_data)?
            .join("Openflow")
            .join("startup")),
        Some(Platform::Linux) => Ok(state_root(environment)?.join("openflow").join("startup")),
        None => Err(unavailable()),
    }
}

pub fn resolve_storage_paths(
    data_directory: Option<PathBuf>,
) -> Result<(PathBuf, PathBuf, PathBuf), AppError> {
    let environment = DirectoryEnvironment::current();
    let data = match data_directory {
        Some(directory) if directory.is_absolute() => directory,
        Some(_) => {
            return Err(AppError::new(ErrorCode::from_static(
                "workspace.invalid_path",
            )));
        }
        None => default_data_directory(&environment)?,
    };
    let installation = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .or_else(|| data.parent().map(Path::to_path_buf))
        .ok_or_else(unavailable)?;
    let logs = data.join("logs");
    Ok((data, installation, logs))
}

fn default_data_directory(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError> {
    match environment.platform {
        Some(Platform::Macos) => Ok(application_support(environment)?.join("Openflow")),
        Some(Platform::Windows) => Ok(absolute(&environment.local_app_data)?
            .join("Openflow")
            .join("data")),
        Some(Platform::Linux) => Ok(data_root(environment)?.join("openflow").join("data")),
        None => Err(unavailable()),
    }
}

fn data_root(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError> {
    match environment.xdg_data_home.as_deref() {
        Some(path) if path.is_absolute() => Ok(path.to_path_buf()),
        Some(_) | None => Ok(absolute(&environment.home)?.join(".local").join("share")),
    }
}

fn application_support(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError> {
    Ok(absolute(&environment.home)?.join("Library/Application Support"))
}

fn state_root(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError> {
    match environment.xdg_state_home.as_deref() {
        Some(path) if path.is_absolute() => Ok(path.to_path_buf()),
        Some(_) | None => Ok(absolute(&environment.home)?.join(".local").join("state")),
    }
}

fn absolute(value: &Option<PathBuf>) -> Result<&Path, AppError> {
    match value.as_deref() {
        Some(path) if path.is_absolute() => Ok(path),
        Some(_) | None => Err(unavailable()),
    }
}

fn unavailable() -> AppError {
    AppError::new(ErrorCode::from_static(UNAVAILABLE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_openflow_directory_uses_home_dot_openflow() {
        let home = std::env::temp_dir().join("openflow-home-test");
        let environment = DirectoryEnvironment {
            platform: Some(Platform::Linux),
            home: Some(home.clone()),
            local_app_data: None,
            xdg_data_home: None,
            xdg_state_home: None,
        };
        let resolved = user_openflow_directory(&environment);
        assert_eq!(resolved.ok(), Some(home.join(".openflow")));
    }

    #[test]
    fn user_openflow_directory_rejects_relative_home() {
        let environment = DirectoryEnvironment {
            platform: Some(Platform::Macos),
            home: Some(PathBuf::from("relative/home")),
            local_app_data: None,
            xdg_data_home: None,
            xdg_state_home: None,
        };
        assert!(user_openflow_directory(&environment).is_err());
    }
}
