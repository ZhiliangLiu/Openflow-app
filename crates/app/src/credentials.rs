use logging::Secret;

use crate::AppHandle;
use crate::contracts::{AppError, CredentialKey, CredentialStore, ErrorCode};

const SERVICE: &str = "OpenFlow";

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemCredentialStore;

impl SystemCredentialStore {
    pub fn new() -> Self {
        Self
    }

    fn entry(key: &CredentialKey) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(SERVICE, key.as_str()).map_err(store_error)
    }
}

impl CredentialStore for SystemCredentialStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError> {
        match Self::entry(key)?.get_password() {
            Ok(secret) => Ok(Some(Secret::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(store_error(error)),
        }
    }

    fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError> {
        Self::entry(key)?
            .set_password(secret.expose())
            .map_err(store_error)
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), AppError> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(store_error(error)),
        }
    }
}

fn store_error(error: keyring::Error) -> AppError {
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
