//! Key-value storage for apps, kept in memory.
//!
//! One [`Storage`] holds the data of every app a host runs. An app is only ever given an
//! [`AppStorage`], which is tied to its own name and has no way to name another app. That
//! is what keeps apps out of each other's data: not a check an app could skip, but the
//! absence of any way to ask.
//!
//! Data lives as long as the `Storage` value does. Saving it to disk is an open issue.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// The longest key, in bytes.
pub const MAX_KEY_BYTES: usize = 256;

/// The most one app may store, in bytes of keys and values together.
pub const MAX_APP_BYTES: usize = 1024 * 1024;

type Entries = HashMap<Vec<u8>, Vec<u8>>;

/// The storage of every app. Cheap to clone: clones share the same data.
#[derive(Clone, Debug, Default)]
pub struct Storage {
    apps: Arc<Mutex<HashMap<String, Entries>>>,
}

impl Storage {
    /// Empty storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// The storage of the app called `app`, and nothing else.
    pub fn for_app(&self, app: &str) -> AppStorage {
        AppStorage {
            storage: self.clone(),
            app: app.to_owned(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entries>> {
        // A panic while holding the lock can't leave the map half-changed, so carry on.
        self.apps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Why a write was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    /// The key is empty or longer than [`MAX_KEY_BYTES`].
    #[error("keys must be 1 to {MAX_KEY_BYTES} bytes")]
    InvalidKey,
    /// The write would take the app over [`MAX_APP_BYTES`].
    #[error("the app would be storing more than {MAX_APP_BYTES} bytes")]
    QuotaExceeded,
}

/// One app's storage.
#[derive(Clone, Debug)]
pub struct AppStorage {
    storage: Storage,
    app: String,
}

impl AppStorage {
    /// The value of `key`, if it is set.
    pub fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.storage.lock().get(&self.app)?.get(key).cloned()
    }

    /// Sets `key` to `value`.
    pub fn set(&self, key: &[u8], value: &[u8]) -> Result<(), StorageError> {
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            return Err(StorageError::InvalidKey);
        }
        let mut apps = self.storage.lock();
        let entries = apps.entry(self.app.clone()).or_default();
        let used: usize = entries
            .iter()
            .filter(|(k, _)| k.as_slice() != key)
            .map(|(k, v)| k.len() + v.len())
            .sum();
        if used + key.len() + value.len() > MAX_APP_BYTES {
            return Err(StorageError::QuotaExceeded);
        }
        entries.insert(key.to_vec(), value.to_vec());
        Ok(())
    }
}
