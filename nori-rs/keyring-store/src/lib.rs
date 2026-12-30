#[cfg(target_os = "macos")]
use apple_native_keyring_store::keychain::Store;
use keyring_core::Entry;
use keyring_core::Error as KeyringError;
use keyring_core::api::CredentialStoreApi as _;
use std::error::Error;
use std::fmt;
use std::fmt::Debug;
use tracing::trace;
#[cfg(target_os = "windows")]
use windows_native_keyring_store::Store;
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd"))]
use zbus_secret_service_keyring_store::Store;

#[derive(Debug)]
pub enum CredentialStoreError {
    Other(KeyringError),
}

impl CredentialStoreError {
    pub fn new(error: KeyringError) -> Self {
        Self::Other(error)
    }

    pub fn message(&self) -> String {
        match self {
            Self::Other(error) => error.to_string(),
        }
    }

    pub fn into_error(self) -> KeyringError {
        match self {
            Self::Other(error) => error,
        }
    }
}

impl fmt::Display for CredentialStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Other(error) => write!(f, "{error}"),
        }
    }
}

impl Error for CredentialStoreError {}

/// Shared credential store abstraction for keyring-backed implementations.
pub trait KeyringStore: Debug + Send + Sync {
    fn load(&self, service: &str, account: &str) -> Result<Option<String>, CredentialStoreError>;
    fn save(&self, service: &str, account: &str, value: &str) -> Result<(), CredentialStoreError>;
    fn delete(&self, service: &str, account: &str) -> Result<bool, CredentialStoreError>;
}

#[derive(Debug)]
pub struct DefaultKeyringStore;

/// Opens the platform store for each call, so a long-running process recovers
/// when the keyring or its D-Bus connection comes back.
fn open_entry(service: &str, account: &str) -> Result<Entry, CredentialStoreError> {
    Store::new()
        .and_then(|store| store.build(service, account, None))
        .map_err(CredentialStoreError::new)
}

impl KeyringStore for DefaultKeyringStore {
    fn load(&self, service: &str, account: &str) -> Result<Option<String>, CredentialStoreError> {
        trace!("keyring.load start, service={service}, account={account}");
        let entry = open_entry(service, account)?;
        match entry.get_password() {
            Ok(password) => {
                trace!("keyring.load success, service={service}, account={account}");
                Ok(Some(password))
            }
            Err(keyring_core::Error::NoEntry) => {
                trace!("keyring.load no entry, service={service}, account={account}");
                Ok(None)
            }
            Err(error) => {
                trace!("keyring.load error, service={service}, account={account}, error={error}");
                Err(CredentialStoreError::new(error))
            }
        }
    }

    fn save(&self, service: &str, account: &str, value: &str) -> Result<(), CredentialStoreError> {
        trace!(
            "keyring.save start, service={service}, account={account}, value_len={}",
            value.len()
        );
        let entry = open_entry(service, account)?;
        match entry.set_password(value) {
            Ok(()) => {
                trace!("keyring.save success, service={service}, account={account}");
                Ok(())
            }
            Err(error) => {
                trace!("keyring.save error, service={service}, account={account}, error={error}");
                Err(CredentialStoreError::new(error))
            }
        }
    }

    fn delete(&self, service: &str, account: &str) -> Result<bool, CredentialStoreError> {
        trace!("keyring.delete start, service={service}, account={account}");
        let entry = open_entry(service, account)?;
        match entry.delete_credential() {
            Ok(()) => {
                trace!("keyring.delete success, service={service}, account={account}");
                Ok(true)
            }
            Err(keyring_core::Error::NoEntry) => {
                trace!("keyring.delete no entry, service={service}, account={account}");
                Ok(false)
            }
            Err(error) => {
                trace!("keyring.delete error, service={service}, account={account}, error={error}");
                Err(CredentialStoreError::new(error))
            }
        }
    }
}

pub mod tests {
    use super::CredentialStoreError;
    use super::KeyringStore;
    use keyring_core::Error as KeyringError;
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::MutexGuard;
    use std::sync::PoisonError;

    #[derive(Default, Debug)]
    struct MockCredential {
        password: Option<String>,
        next_error: Option<KeyringError>,
    }

    /// In-memory keyring. An error set with [`MockKeyringStore::set_error`] is
    /// returned once, by the next operation on that account.
    #[derive(Default, Clone, Debug)]
    pub struct MockKeyringStore {
        credentials: Arc<Mutex<HashMap<String, MockCredential>>>,
    }

    impl MockKeyringStore {
        fn credentials(&self) -> MutexGuard<'_, HashMap<String, MockCredential>> {
            self.credentials
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        }

        pub fn saved_value(&self, account: &str) -> Option<String> {
            self.load("", account).ok().flatten()
        }

        pub fn set_error(&self, account: &str, error: KeyringError) {
            self.credentials()
                .entry(account.to_string())
                .or_default()
                .next_error = Some(error);
        }

        pub fn contains(&self, account: &str) -> bool {
            self.credentials().contains_key(account)
        }
    }

    impl KeyringStore for MockKeyringStore {
        fn load(
            &self,
            _service: &str,
            account: &str,
        ) -> Result<Option<String>, CredentialStoreError> {
            let mut credentials = self.credentials();
            let Some(credential) = credentials.get_mut(account) else {
                return Ok(None);
            };
            match credential.next_error.take() {
                Some(error) => Err(CredentialStoreError::new(error)),
                None => Ok(credential.password.clone()),
            }
        }

        fn save(
            &self,
            _service: &str,
            account: &str,
            value: &str,
        ) -> Result<(), CredentialStoreError> {
            let mut credentials = self.credentials();
            let credential = credentials.entry(account.to_string()).or_default();
            if let Some(error) = credential.next_error.take() {
                return Err(CredentialStoreError::new(error));
            }
            credential.password = Some(value.to_string());
            Ok(())
        }

        fn delete(&self, _service: &str, account: &str) -> Result<bool, CredentialStoreError> {
            let mut credentials = self.credentials();
            let Some(credential) = credentials.get_mut(account) else {
                return Ok(false);
            };
            if let Some(error) = credential.next_error.take() {
                return Err(CredentialStoreError::new(error));
            }
            let removed = credential.password.is_some();
            credentials.remove(account);
            Ok(removed)
        }
    }
}
