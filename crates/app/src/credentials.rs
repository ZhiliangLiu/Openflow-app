use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use logging::Secret;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::AppHandle;
use crate::contracts::{AppError, CredentialKey, CredentialStore, ErrorCode};

const SERVICE: &str = "OpenFlow";
const CREDENTIALS_FILE_VERSION: u64 = 1;

#[derive(Deserialize)]
struct CredentialsFile {
    version: u64,
    entries: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct CredentialsFileRef<'a> {
    version: u64,
    entries: &'a BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemCredentialStore;

impl SystemCredentialStore {
    pub fn new() -> Self {
        Self
    }

    fn entry(key: &CredentialKey) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(SERVICE, key.as_str()).map_err(credentials_error)
    }
}

impl CredentialStore for SystemCredentialStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError> {
        match Self::entry(key)?.get_password() {
            Ok(secret) => Ok(Some(Secret::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(credentials_error(error)),
        }
    }

    fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError> {
        Self::entry(key)?
            .set_password(secret.expose())
            .map_err(credentials_error)
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), AppError> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(credentials_error(error)),
        }
    }
}

pub struct FileCredentialStore {
    path: PathBuf,
    legacy: Option<Arc<dyn CredentialStore>>,
    lock: Mutex<()>,
}

impl FileCredentialStore {
    pub fn new(path: impl Into<PathBuf>, legacy: Option<Arc<dyn CredentialStore>>) -> Self {
        Self {
            path: path.into(),
            legacy,
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<BTreeMap<String, String>, AppError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(error) => return Err(credentials_error(error)),
        };
        let file: CredentialsFile = serde_json::from_slice(&bytes).map_err(credentials_error)?;
        if file.version != CREDENTIALS_FILE_VERSION {
            return Err(credentials_error(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported credentials file version {}", file.version),
            )));
        }
        Ok(file.entries)
    }

    fn write(&self, entries: &BTreeMap<String, String>) -> Result<(), AppError> {
        let parent = self.path.parent().ok_or_else(|| {
            credentials_error(io::Error::new(
                io::ErrorKind::InvalidInput,
                "credentials file path has no parent directory",
            ))
        })?;
        ensure_private_parent(parent)?;
        let temporary = parent.join(format!(".credentials.{}.tmp", Uuid::new_v4()));
        let result = (|| -> Result<(), AppError> {
            let mut file = open_private_new(&temporary)?;
            let bytes = serde_json::to_vec(&CredentialsFileRef {
                version: CREDENTIALS_FILE_VERSION,
                entries,
            })
            .map_err(credentials_error)?;
            file.write_all(&bytes).map_err(credentials_error)?;
            file.sync_all().map_err(credentials_error)?;
            drop(file);
            fs::rename(&temporary, &self.path).map_err(credentials_error)
        })();
        if result.is_err()
            && let Err(cleanup_error) = fs::remove_file(&temporary)
            && cleanup_error.kind() != io::ErrorKind::NotFound
        {
            logging::warn!(
                reason = %cleanup_error,
                "credential temporary file cleanup failed"
            );
        }
        result
    }

    fn insert_locked(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError> {
        let mut entries = self.read()?;
        entries.insert(key.as_str().to_owned(), secret.expose().clone());
        self.write(&entries)
    }

    fn remove_locked(&self, key: &CredentialKey) -> Result<(), AppError> {
        let mut entries = self.read()?;
        if entries.remove(key.as_str()).is_some() {
            self.write(&entries)?;
        }
        Ok(())
    }

    fn acquire_process_lock(&self) -> Result<fs::File, AppError> {
        let parent = self.path.parent().ok_or_else(|| {
            credentials_error(io::Error::new(
                io::ErrorKind::InvalidInput,
                "credentials file path has no parent directory",
            ))
        })?;
        ensure_private_parent(parent)?;
        let lock_path = parent.join(".credentials.lock");
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock_file = options.open(&lock_path).map_err(credentials_error)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            lock_file
                .set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(credentials_error)?;
        }
        lock_file.lock().map_err(credentials_error)?;
        Ok(lock_file)
    }
}

impl CredentialStore for FileCredentialStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError> {
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let _process_lock = self.acquire_process_lock()?;
        let mut entries = self.read()?;
        if let Some(secret) = entries.get(key.as_str()) {
            return Ok(Some(Secret::new(secret.clone())));
        }
        let Some(legacy) = &self.legacy else {
            return Ok(None);
        };
        let secret = match legacy.get(key) {
            Ok(secret) => secret,
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "legacy credential read failed"
                );
                return Ok(None);
            }
        };
        let Some(secret) = secret else {
            return Ok(None);
        };
        entries.insert(key.as_str().to_owned(), secret.expose().to_owned());
        match self.write(&entries) {
            Ok(()) => {
                if let Err(error) = legacy.delete(key) {
                    logging::warn!(
                        error.code = %error.code(),
                        "legacy credential cleanup failed"
                    );
                }
            }
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "credential migration failed"
                );
            }
        }
        Ok(Some(secret))
    }

    fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError> {
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let _process_lock = self.acquire_process_lock()?;
        self.insert_locked(key, secret)?;
        if let Some(legacy) = &self.legacy
            && let Err(error) = legacy.delete(key)
        {
            logging::warn!(
                error.code = %error.code(),
                "legacy credential cleanup failed"
            );
        }
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), AppError> {
        let _guard = self.lock.lock().unwrap_or_else(|error| error.into_inner());
        let _process_lock = self.acquire_process_lock()?;
        self.remove_locked(key)?;
        if let Some(legacy) = &self.legacy
            && let Err(error) = legacy.delete(key)
        {
            logging::warn!(
                error.code = %error.code(),
                "legacy credential cleanup failed"
            );
        }
        Ok(())
    }
}

fn ensure_private_parent(parent: &Path) -> Result<(), AppError> {
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    fs::create_dir_all(parent).map_err(credentials_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
            .map_err(credentials_error)?;
    }
    Ok(())
}

fn open_private_new(path: &Path) -> Result<fs::File, AppError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(credentials_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(credentials_error)?;
    }
    Ok(file)
}

fn credentials_error(error: impl std::error::Error + Send + Sync + 'static) -> AppError {
    AppError::builder(ErrorCode::from_static("app.credential_store_unavailable"))
        .source(error)
        .build()
}

pub(crate) struct StagedCredential {
    key: CredentialKey,
    previous: Option<Secret<String>>,
}

impl AppHandle {
    pub(crate) fn credential(
        &self,
        key: &CredentialKey,
    ) -> Result<Option<Secret<String>>, AppError> {
        self.0.credentials.get(key)
    }

    pub(crate) fn set_credential(
        &self,
        key: &CredentialKey,
        secret: &Secret<String>,
    ) -> Result<(), AppError> {
        self.0.credentials.set(key, secret)
    }

    pub(crate) fn delete_credential(&self, key: &CredentialKey) -> Result<(), AppError> {
        self.0.credentials.delete(key)
    }

    pub(crate) fn stage_credential(
        &self,
        key: &CredentialKey,
        secret: &Secret<String>,
    ) -> Result<StagedCredential, AppError> {
        let previous = self.credential(key)?;
        self.set_credential(key, secret)?;
        Ok(StagedCredential {
            key: key.clone(),
            previous,
        })
    }

    pub(crate) fn rollback_credentials(&self, staged: Vec<StagedCredential>) {
        for staged in staged.into_iter().rev() {
            let result = match staged.previous {
                Some(secret) => self.set_credential(&staged.key, &secret),
                None => self.delete_credential(&staged.key),
            };
            if let Err(error) = result {
                logging::warn!(
                    error.code = %error.code(),
                    "app.credential_rollback_failed"
                );
            }
        }
    }

    pub(crate) fn apply_credential_deletes<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a CredentialKey>,
    ) {
        for key in keys {
            if let Err(error) = self.delete_credential(key) {
                logging::warn!(
                    error.code = %error.code(),
                    "app.credential_cleanup_failed"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct MemoryLegacy {
        values: Mutex<BTreeMap<String, String>>,
    }

    impl MemoryLegacy {
        fn with(key: &CredentialKey, secret: &str) -> Self {
            let legacy = Self::default();
            legacy
                .values
                .lock()
                .expect("legacy")
                .insert(key.as_str().to_owned(), secret.to_owned());
            legacy
        }

        fn value(&self, key: &CredentialKey) -> Option<String> {
            self.values
                .lock()
                .expect("legacy")
                .get(key.as_str())
                .cloned()
        }
    }

    impl CredentialStore for MemoryLegacy {
        fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError> {
            Ok(self.value(key).map(Secret::new))
        }

        fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError> {
            self.values
                .lock()
                .expect("legacy")
                .insert(key.as_str().to_owned(), secret.expose().clone());
            Ok(())
        }

        fn delete(&self, key: &CredentialKey) -> Result<(), AppError> {
            self.values.lock().expect("legacy").remove(key.as_str());
            Ok(())
        }
    }

    struct FailingLegacy;

    impl CredentialStore for FailingLegacy {
        fn get(&self, _key: &CredentialKey) -> Result<Option<Secret<String>>, AppError> {
            Err(AppError::new(ErrorCode::from_static(
                "app.credential_store_unavailable",
            )))
        }

        fn set(&self, _key: &CredentialKey, _secret: &Secret<String>) -> Result<(), AppError> {
            Err(AppError::new(ErrorCode::from_static(
                "app.credential_store_unavailable",
            )))
        }

        fn delete(&self, _key: &CredentialKey) -> Result<(), AppError> {
            Err(AppError::new(ErrorCode::from_static(
                "app.credential_store_unavailable",
            )))
        }
    }

    fn entries(path: &Path) -> BTreeMap<String, String> {
        let file: CredentialsFile =
            serde_json::from_slice(&fs::read(path).expect("read")).expect("json");
        file.entries
    }

    fn key() -> CredentialKey {
        CredentialKey::text_provider("deepseek").expect("key")
    }

    fn secret(value: &str) -> Secret<String> {
        Secret::new(value.to_owned())
    }

    #[test]
    fn missing_file_reads_as_empty() {
        let temp = tempfile::tempdir().expect("temp");
        let store = FileCredentialStore::new(temp.path().join("credentials.json"), None);
        assert!(store.get(&key()).expect("get").is_none());
        assert!(store.delete(&key()).is_ok());
    }

    #[test]
    fn set_get_and_delete_round_trip() {
        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("credentials.json");
        let store = FileCredentialStore::new(path.as_path(), None);
        let key = key();
        store.set(&key, &secret("first")).expect("set");
        assert_eq!(
            store.get(&key).expect("get").map(Secret::into_inner),
            Some("first".to_owned())
        );
        store.set(&key, &secret("second")).expect("update");
        assert_eq!(
            store.get(&key).expect("get").map(Secret::into_inner),
            Some("second".to_owned())
        );
        assert_eq!(
            entries(&path).get(key.as_str()).map(String::as_str),
            Some("second")
        );
        store.delete(&key).expect("delete");
        assert!(store.get(&key).expect("get").is_none());
        assert!(entries(&path).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn credentials_file_mode_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("credentials.json");
        let store = FileCredentialStore::new(path.as_path(), None);
        store.set(&key(), &secret("value")).expect("set");
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let leftover = fs::read_dir(temp.path())
            .expect("read temp")
            .filter_map(Result::ok)
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.starts_with(".credentials.") && name.as_ref() != ".credentials.lock"
            })
            .count();
        assert_eq!(leftover, 0);
    }

    #[test]
    fn corrupt_file_is_reported_without_being_overwritten() {
        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("credentials.json");
        let bytes = b"{not json".to_vec();
        fs::write(&path, &bytes).expect("write");
        let store = FileCredentialStore::new(path.as_path(), None);
        let key = key();
        assert_eq!(
            store.get(&key).expect_err("corrupt").code().as_str(),
            "app.credential_store_unavailable"
        );
        assert_eq!(
            store
                .set(&key, &secret("value"))
                .expect_err("corrupt")
                .code()
                .as_str(),
            "app.credential_store_unavailable"
        );
        assert_eq!(fs::read(&path).expect("read"), bytes);
    }

    #[test]
    fn unknown_version_is_reported_without_being_overwritten() {
        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("credentials.json");
        let bytes = br#"{"version":2,"entries":{"text-provider:deepseek":"secret"}}"#.to_vec();
        fs::write(&path, &bytes).expect("write");
        let store = FileCredentialStore::new(path.as_path(), None);
        assert_eq!(
            store.get(&key()).expect_err("version").code().as_str(),
            "app.credential_store_unavailable"
        );
        assert_eq!(fs::read(&path).expect("read"), bytes);
    }

    #[test]
    fn legacy_secret_migrates_to_file_and_is_removed() {
        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("credentials.json");
        let key = key();
        let legacy = Arc::new(MemoryLegacy::with(&key, "legacy"));
        let store = FileCredentialStore::new(
            path.as_path(),
            Some(legacy.clone() as Arc<dyn CredentialStore>),
        );
        assert_eq!(
            store.get(&key).expect("get").map(Secret::into_inner),
            Some("legacy".to_owned())
        );
        assert_eq!(legacy.value(&key), None);
        assert_eq!(
            entries(&path).get(key.as_str()).map(String::as_str),
            Some("legacy")
        );
    }

    #[test]
    fn legacy_failure_does_not_fail_file_reads() {
        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("credentials.json");
        let store = FileCredentialStore::new(
            path.as_path(),
            Some(Arc::new(FailingLegacy) as Arc<dyn CredentialStore>),
        );
        assert!(store.get(&key()).expect("get").is_none());
        store.set(&key(), &secret("file")).expect("set");
        assert_eq!(
            store.get(&key()).expect("get").map(Secret::into_inner),
            Some("file".to_owned())
        );
    }

    #[test]
    fn delete_removes_file_and_legacy_entries() {
        let temp = tempfile::tempdir().expect("temp");
        let path = temp.path().join("credentials.json");
        let key = key();
        let legacy = Arc::new(MemoryLegacy::with(&key, "legacy"));
        let store = FileCredentialStore::new(
            path.as_path(),
            Some(legacy.clone() as Arc<dyn CredentialStore>),
        );
        store.set(&key, &secret("file")).expect("set");
        assert_eq!(legacy.value(&key), None);
        assert_eq!(
            store.get(&key).expect("get").map(Secret::into_inner),
            Some("file".to_owned())
        );
        store.delete(&key).expect("delete");
        assert!(store.get(&key).expect("get").is_none());
        assert_eq!(legacy.value(&key), None);
        assert!(entries(&path).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn parent_directory_and_lock_file_use_private_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp");
        let dir = temp.path().join("private-creds");
        let path = dir.join("credentials.json");
        let store = FileCredentialStore::new(path.as_path(), None);
        store.set(&key(), &secret("value")).expect("set");
        let dir_mode = fs::metadata(&dir).expect("dir meta").permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let lock_mode = fs::metadata(dir.join(".credentials.lock"))
            .expect("lock meta")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(lock_mode, 0o600);
    }
}
