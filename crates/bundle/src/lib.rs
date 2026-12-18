//! Packs an app into one `.ort` file, and checks and unpacks it again.
//!
//! A bundle (format 1) is a tar archive:
//!
//! ```text
//! hello-world-0.1.0.ort
//! ├── openrt-bundle.json   the index: the format version, and every file's size and BLAKE3 hash
//! ├── app.toml
//! └── hello.wasm           the entry named in app.toml
//! ```
//!
//! The index always comes first, and the files follow in order of their paths. Every tar
//! header is written the same way (mode 0644, owner 0, time 0), so packing the same app
//! twice gives the same bytes. The bundle's [`Digest`] is the BLAKE3 hash of the index,
//! which lists the hash of every file, so it changes if any byte of any file does.
//!
//! [`Bundle::read`] checks everything before anything is used: the index comes first, it
//! lists exactly the files present, every hash matches, and every path stays inside the
//! bundle.
//!
//! The full format is in `docs/application-format.md`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use openrt_manifest::{Manifest, ManifestError};
use serde::{Deserialize, Serialize};

/// The bundle format this crate writes and reads.
pub const FORMAT_VERSION: u32 = 1;
/// The name of the index, the first file in every bundle.
pub const INDEX_PATH: &str = "openrt-bundle.json";
/// The name of the manifest inside a bundle.
pub const MANIFEST_PATH: &str = "app.toml";
/// The most bytes of files a bundle may hold.
pub const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;

/// Why a bundle couldn't be made, read or unpacked.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    /// A file couldn't be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
    /// The bundle is damaged, or breaks one of the format's rules.
    #[error("not a valid bundle: {0}")]
    Invalid(String),
    /// A file's contents don't match the hash in the index.
    #[error("`{0}` doesn't match its hash in the index: the bundle is corrupted or was changed")]
    HashMismatch(String),
    /// `app.toml` is invalid.
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    /// The entry named in `app.toml` is missing.
    #[error("app.toml names `{0}` as the entry, but it's not in the app")]
    NoEntry(String),
}

fn invalid(message: impl fmt::Display) -> BundleError {
    BundleError::Invalid(message.to_string())
}

/// The BLAKE3 hash that identifies a bundle's contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest(blake3::Hash);

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "blake3:{}", self.0.to_hex())
    }
}

/// The index stored as the first file of every bundle.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: u32,
    files: Vec<IndexEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexEntry {
    path: String,
    size: u64,
    blake3: String,
}

/// A checked app: its manifest and every file, held in memory.
#[derive(Clone, Debug)]
pub struct Bundle {
    manifest: Manifest,
    files: BTreeMap<String, Vec<u8>>,
}

impl Bundle {
    /// Collects an app from its folder: `app.toml` and the entry it names. Nothing else
    /// is packed, so source code and other build output stay out.
    pub fn from_dir(dir: impl AsRef<Path>) -> Result<Self, BundleError> {
        let dir = dir.as_ref();
        let read =
            |path: PathBuf| fs::read(&path).map_err(|source| BundleError::Io { path, source });

        let manifest_bytes = read(dir.join(MANIFEST_PATH))?;
        let manifest = Manifest::from_slice(&manifest_bytes)?;
        if !dir.join(&manifest.entry).is_file() {
            return Err(BundleError::NoEntry(manifest.entry));
        }
        let entry_bytes = read(dir.join(&manifest.entry))?;

        Self::from_files(BTreeMap::from([
            (MANIFEST_PATH.to_owned(), manifest_bytes),
            (manifest.entry, entry_bytes),
        ]))
    }

    /// Makes a bundle from files already in memory, keyed by their path in the bundle.
    pub fn from_files(files: BTreeMap<String, Vec<u8>>) -> Result<Self, BundleError> {
        for path in files.keys() {
            check_path(path)?;
        }
        let total: u64 = files.values().map(|data| data.len() as u64).sum();
        if total > MAX_BUNDLE_BYTES {
            return Err(invalid(format!(
                "it holds {total} bytes of files; the most is {MAX_BUNDLE_BYTES}"
            )));
        }
        let manifest_bytes = files
            .get(MANIFEST_PATH)
            .ok_or_else(|| invalid("there is no app.toml"))?;
        let manifest = Manifest::from_slice(manifest_bytes)?;
        if !files.contains_key(&manifest.entry) {
            return Err(BundleError::NoEntry(manifest.entry));
        }
        Ok(Self { manifest, files })
    }

    /// The app's manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The app's WebAssembly module.
    pub fn wasm(&self) -> &[u8] {
        // `from_files` checked that the entry is there.
        self.files
            .get(&self.manifest.entry)
            .map_or(&[], Vec::as_slice)
    }

    /// Every file, keyed by its path in the bundle.
    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    /// The file name a bundle of this app should have, e.g. `hello-world-0.1.0.ort`.
    pub fn file_name(&self) -> String {
        format!("{}-{}.ort", self.manifest.name, self.manifest.version)
    }

    fn index_bytes(&self) -> Vec<u8> {
        let index = Index {
            format: FORMAT_VERSION,
            files: self
                .files
                .iter()
                .map(|(path, data)| IndexEntry {
                    path: path.clone(),
                    size: data.len() as u64,
                    blake3: blake3::hash(data).to_hex().to_string(),
                })
                .collect(),
        };
        // Turning these plain structs into JSON can't fail.
        serde_json::to_vec(&index).unwrap_or_default()
    }

    /// The hash that identifies this bundle's contents.
    pub fn digest(&self) -> Digest {
        Digest(blake3::hash(&self.index_bytes()))
    }

    /// The bundle as bytes. The same files always give the same bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        // Writing to a Vec can only fail if a path is too long for tar, and
        // `check_path` has already ruled that out.
        let _ = append(&mut builder, INDEX_PATH, &self.index_bytes());
        for (path, data) in &self.files {
            let _ = append(&mut builder, path, data);
        }
        builder.into_inner().unwrap_or_default()
    }

    /// Writes the bundle to `path`.
    pub fn write_to_path(&self, path: impl AsRef<Path>) -> Result<(), BundleError> {
        let path = path.as_ref();
        fs::write(path, self.to_bytes()).map_err(|source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Reads and checks a bundle.
    pub fn read(input: impl Read) -> Result<Self, BundleError> {
        let mut archive = tar::Archive::new(input);
        let mut entries = archive.entries().map_err(invalid)?;

        let mut first = entries
            .next()
            .ok_or_else(|| invalid("the archive is empty"))?
            .map_err(invalid)?;
        if entry_path(&first)? != INDEX_PATH {
            return Err(invalid(format!("the first file must be {INDEX_PATH}")));
        }
        let index: Index = serde_json::from_slice(&read_entry(&mut first)?)
            .map_err(|e| invalid(format!("{INDEX_PATH} can't be read: {e}")))?;
        if index.format != FORMAT_VERSION {
            return Err(invalid(format!(
                "it uses format {}, but this openrt reads format {FORMAT_VERSION}",
                index.format
            )));
        }
        let mut expected: BTreeMap<String, IndexEntry> = index
            .files
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect();

        let mut files = BTreeMap::new();
        for entry in entries {
            let mut entry = entry.map_err(invalid)?;
            let path = entry_path(&entry)?;
            // Removing it means a second copy of the same path is refused too.
            let listed = expected.remove(&path).ok_or_else(|| {
                invalid(format!(
                    "`{path}` is not listed in the index, or appears twice"
                ))
            })?;
            let data = read_entry(&mut entry)?;
            if data.len() as u64 != listed.size
                || blake3::hash(&data).to_hex().as_str() != listed.blake3
            {
                return Err(BundleError::HashMismatch(path));
            }
            files.insert(path, data);
        }
        if let Some(path) = expected.keys().next() {
            return Err(invalid(format!(
                "`{path}` is listed in the index but missing"
            )));
        }
        // Checks the paths, the total size and the manifest.
        Self::from_files(files)
    }

    /// Reads and checks the bundle at `path`.
    pub fn read_path(path: impl AsRef<Path>) -> Result<Self, BundleError> {
        let path = path.as_ref();
        let file = fs::File::open(path).map_err(|source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::read(io::BufReader::new(file))
    }

    /// Unpacks every file into `dir`, which is created if needed. Existing files are never
    /// overwritten: unpacking fails instead.
    pub fn extract_to(&self, dir: impl AsRef<Path>) -> Result<(), BundleError> {
        for (path, data) in &self.files {
            // `check_path` has ruled out absolute paths and `..`, so this stays in `dir`.
            let target = dir.as_ref().join(path);
            let io = |source| BundleError::Io {
                path: target.clone(),
                source,
            };
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(io)?;
            }
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .and_then(|mut file| file.write_all(data))
                .map_err(io)?;
        }
        Ok(())
    }
}

/// Paths in a bundle must stay inside it: relative, `/` between folders, no empty, `.`
/// or `..` parts, no `\` or `:`, and at most 255 bytes.
fn check_path(path: &str) -> Result<(), BundleError> {
    let bad = path.is_empty()
        || path.len() > 255
        || path == INDEX_PATH
        || path.starts_with('/')
        || path.contains(['\\', ':', '\0'])
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        Err(invalid(format!("the path `{path}` is not allowed")))
    } else {
        Ok(())
    }
}

/// The path of a tar entry. Only regular files are allowed: no links or folders.
fn entry_path<R: Read>(entry: &tar::Entry<'_, R>) -> Result<String, BundleError> {
    let raw = entry.path_bytes();
    let path = String::from_utf8_lossy(&raw).into_owned();
    if entry.header().entry_type() != tar::EntryType::Regular {
        return Err(invalid(format!("`{path}` is not a regular file")));
    }
    Ok(path)
}

/// Reads one entry, refusing anything too big before reading it.
fn read_entry<R: Read>(entry: &mut tar::Entry<'_, R>) -> Result<Vec<u8>, BundleError> {
    let size = entry.header().size().map_err(invalid)?;
    if size > MAX_BUNDLE_BYTES {
        return Err(invalid(format!("a file is {size} bytes, which is too big")));
    }
    let mut data = Vec::new();
    entry.read_to_end(&mut data).map_err(invalid)?;
    Ok(data)
}

/// Appends a file with a header that doesn't depend on who packed it, or when.
fn append<W: Write>(builder: &mut tar::Builder<W>, path: &str, data: &[u8]) -> io::Result<()> {
    let mut header = tar::Header::new_ustar();
    header.set_path(path)?;
    header.set_size(data.len() as u64);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_cksum();
    builder.append(&header, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "manifest_version = 1\n[app]\nname = \"hello-world\"\nversion = \"0.1.0\"\n[execution]\nentry = \"hello.wasm\"\n";
    /// The smallest valid module. Its contents don't matter to bundles.
    const WASM: &[u8] = b"\0asm\x01\0\0\0";

    fn bundle() -> Bundle {
        Bundle::from_files(BTreeMap::from([
            (MANIFEST_PATH.to_owned(), MANIFEST.as_bytes().to_vec()),
            ("hello.wasm".to_owned(), WASM.to_vec()),
        ]))
        .unwrap()
    }

    /// Builds a tar by hand, to make archives that `Bundle::to_bytes` never would.
    fn raw_tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, data) in entries {
            let mut header = tar::Header::new_ustar();
            // Set the name directly, so paths `set_path` would refuse can be tested.
            header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
            header.set_size(data.len() as u64);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
        builder.into_inner().unwrap()
    }

    #[test]
    fn packs_the_same_bytes_every_time_and_reads_them_back() {
        let original = bundle();
        assert_eq!(original.to_bytes(), bundle().to_bytes());
        assert_eq!(original.file_name(), "hello-world-0.1.0.ort");

        let read = Bundle::read(original.to_bytes().as_slice()).unwrap();
        assert_eq!(read.files(), original.files());
        assert_eq!(read.digest(), original.digest());

        let dir = tempfile::tempdir().unwrap();
        read.extract_to(dir.path()).unwrap();
        assert_eq!(
            Bundle::from_dir(dir.path()).unwrap().digest(),
            original.digest()
        );
        assert!(read.extract_to(dir.path()).is_err(), "never overwrites");
    }

    #[test]
    fn refuses_files_that_are_not_in_the_index() {
        let bytes = bundle().to_bytes();
        let index = Bundle::read(bytes.as_slice()).unwrap().index_bytes();
        let smuggled = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
            ("extra.wasm", b"surprise"),
        ]);
        let err = Bundle::read(smuggled.as_slice()).unwrap_err();
        assert!(err.to_string().contains("extra.wasm"), "{err}");
    }

    #[test]
    fn refuses_paths_that_leave_the_bundle() {
        for path in ["../evil.wasm", "/etc/passwd", "a/../../evil", "a\\b"] {
            let mut files = bundle().files().clone();
            files.insert(path.to_owned(), b"x".to_vec());
            assert!(Bundle::from_files(files).is_err(), "{path}");
        }
    }
}
