//! Key-value storage for apps, backed by memory or the host's disk.
//!
//! One [`Storage`] holds the data of every app a host runs. An app is only ever given an
//! [`AppStorage`], which is tied to its own name and has no way to name another app. That
//! is what keeps apps out of each other's data: not a check an app could skip, but the
//! absence of any way to ask.

mod disk;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use disk::DiskApp;

/// The longest key, in bytes.
pub const MAX_KEY_BYTES: usize = 256;

/// The most one app may store, in bytes of keys and values together.
pub const MAX_APP_BYTES: usize = 1024 * 1024;

type Entries = HashMap<Vec<u8>, Vec<u8>>;
type MemoryApps = Arc<Mutex<HashMap<String, Entries>>>;

/// The storage of every app. Cheap to clone: clones share the same data.
#[derive(Clone, Debug, Default)]
pub struct Storage {
    backend: StorageBackend,
}

#[derive(Clone, Debug)]
enum StorageBackend {
    Memory(MemoryApps),
    Disk(Arc<PathBuf>),
}

impl Default for StorageBackend {
    fn default() -> Self {
        Self::Memory(MemoryApps::default())
    }
}

impl Storage {
    /// Empty in-memory storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// Persistent storage under a host-controlled directory. The directory is
    /// opened only when an app is given storage.
    pub fn on_disk(root: impl Into<PathBuf>) -> Self {
        Self {
            backend: StorageBackend::Disk(Arc::new(root.into())),
        }
    }

    /// Open one app's storage. With disk storage, the handle and its clones
    /// hold the app's exclusive file lock.
    pub fn for_app(&self, app: &str) -> Result<AppStorage, StorageError> {
        let backend = match &self.backend {
            StorageBackend::Memory(apps) => AppBackend::Memory {
                apps: apps.clone(),
                app: app.to_owned(),
            },
            StorageBackend::Disk(root) => {
                AppBackend::Disk(Arc::new(Mutex::new(DiskApp::open(root, app)?)))
            }
        };
        Ok(AppStorage { backend })
    }
}

/// Why opening or changing storage failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    /// The key is empty or longer than [`MAX_KEY_BYTES`].
    #[error("keys must be 1 to {MAX_KEY_BYTES} bytes")]
    InvalidKey,
    /// The write would take the app over [`MAX_APP_BYTES`].
    #[error("the app would be storing more than {MAX_APP_BYTES} bytes")]
    QuotaExceeded,
    /// The app's name cannot be used as a directory name.
    #[error("{0}")]
    InvalidAppName(String),
    /// The app is already using this directory in another run.
    #[error("storage for `{0}` is in use; wait for the other run to finish")]
    InUse(String),
    /// The host couldn't open, read or save the app's data.
    #[error("{0}")]
    Disk(String),
}

/// One app's storage.
#[derive(Clone, Debug)]
pub struct AppStorage {
    backend: AppBackend,
}

#[derive(Clone, Debug)]
enum AppBackend {
    Memory { apps: MemoryApps, app: String },
    Disk(Arc<Mutex<DiskApp>>),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn check_key(key: &[u8]) -> Result<(), StorageError> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES {
        return Err(StorageError::InvalidKey);
    }
    Ok(())
}

fn used_bytes(entries: &Entries) -> usize {
    entries.iter().map(|(k, v)| k.len() + v.len()).sum()
}

impl AppStorage {
    /// The value of `key`, if it is set.
    pub fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        match &self.backend {
            AppBackend::Memory { apps, app } => lock(apps).get(app)?.get(key).cloned(),
            AppBackend::Disk(disk) => lock(disk).entries.get(key).cloned(),
        }
    }

    /// How much the app is storing, in bytes of keys and values together.
    pub fn used_bytes(&self) -> usize {
        match &self.backend {
            AppBackend::Memory { apps, app } => lock(apps).get(app).map_or(0, used_bytes),
            AppBackend::Disk(disk) => used_bytes(&lock(disk).entries),
        }
    }

    /// Sets `key` to `value`.
    pub fn set(&self, key: &[u8], value: &[u8]) -> Result<(), StorageError> {
        check_key(key)?;
        self.change(|entries| {
            let used: usize = entries
                .iter()
                .filter(|(k, _)| k.as_slice() != key)
                .map(|(k, v)| k.len() + v.len())
                .sum();
            if (used + key.len()).saturating_add(value.len()) > MAX_APP_BYTES {
                return Err(StorageError::QuotaExceeded);
            }
            entries.insert(key.to_vec(), value.to_vec());
            Ok(true)
        })?;
        Ok(())
    }

    /// Removes `key` and returns whether it existed. The next write measures
    /// quota from the remaining entries.
    pub fn delete(&self, key: &[u8]) -> Result<bool, StorageError> {
        check_key(key)?;
        self.change(|entries| Ok(entries.remove(key).is_some()))
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Entries) -> Result<bool, StorageError>,
    ) -> Result<bool, StorageError> {
        match &self.backend {
            AppBackend::Memory { apps, app } => change(lock(apps).entry(app.clone()).or_default()),
            AppBackend::Disk(disk) => {
                let mut disk = lock(disk);
                let mut entries = disk.entries.clone();
                let changed = change(&mut entries)?;
                if changed {
                    disk.save(entries)?;
                }
                Ok(changed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_frees_the_key_and_value_quota() {
        let store = Storage::new().for_app("notes").unwrap();
        let key = [0xff; MAX_KEY_BYTES];
        let value = vec![0; MAX_APP_BYTES - key.len()];
        store.set(&key, &value).unwrap();
        assert_eq!(store.set(b"x", b""), Err(StorageError::QuotaExceeded));

        assert_eq!(store.delete(&key), Ok(true));
        assert_eq!(store.delete(&key), Ok(false));
        store.set(&[0; MAX_KEY_BYTES], &value).unwrap();
    }

    #[test]
    fn disk_storage_reopens_binary_data_and_persists_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let key = b"../\0\xff";
        let value = vec![0xff; MAX_APP_BYTES - key.len()];
        {
            let store = Storage::on_disk(dir.path()).for_app("notes").unwrap();
            store.set(key, &value).unwrap();
            assert_eq!(store.set(b"extra", b""), Err(StorageError::QuotaExceeded));
        }
        assert!(dir.path().join("notes/shared/storage.json").is_file());
        {
            let store = Storage::on_disk(dir.path()).for_app("notes").unwrap();
            assert_eq!(store.get(key).as_deref(), Some(value.as_slice()));
            assert_eq!(store.delete(key), Ok(true));
            store.set(b"empty", b"").unwrap();
        }
        let store = Storage::on_disk(dir.path()).for_app("notes").unwrap();
        assert_eq!(store.get(key), None);
        assert_eq!(store.get(b"empty"), Some(Vec::new()));
    }

    #[test]
    fn disk_storage_refuses_invalid_names_and_a_file_at_the_app_path() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::on_disk(dir.path());
        for name in ["../notes", "notes/other", "notes\\other", "Notes"] {
            assert!(matches!(
                storage.for_app(name),
                Err(StorageError::InvalidAppName(_))
            ));
        }
        let file = dir.path().join("notes");
        std::fs::write(&file, b"existing file").unwrap();
        assert!(matches!(
            storage.for_app("notes"),
            Err(StorageError::Disk(_))
        ));
        assert_eq!(std::fs::read(file).unwrap(), b"existing file");
    }

    #[test]
    fn disk_storage_rejects_corrupt_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("notes/shared");
        std::fs::create_dir_all(&shared).unwrap();
        let file = shared.join("storage.json");
        let partial = b"[[[1],[";
        std::fs::write(&file, partial).unwrap();
        assert!(matches!(
            Storage::on_disk(dir.path()).for_app("notes"),
            Err(StorageError::Disk(_))
        ));
        assert_eq!(std::fs::read(file).unwrap(), partial);
    }

    #[cfg(unix)]
    #[test]
    fn disk_storage_does_not_follow_an_app_directory_link() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), dir.path().join("notes")).unwrap();
        assert!(matches!(
            Storage::on_disk(dir.path()).for_app("notes"),
            Err(StorageError::Disk(_))
        ));
        assert!(!other.path().join("shared").exists());
    }
}
