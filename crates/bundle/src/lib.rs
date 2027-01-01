//! Packs an app into one `.omni` file, and checks and unpacks it again.
//!
//! A bundle is a deterministic tar archive containing the app's files:
//!
//! - **Format 1:** an uncompressed tar archive.
//! - **Format 2:** the same deterministic tar archive compressed as a zstd stream.
//!
//! ```text
//! hello_world-0.1.0.omni
//! ├── omnirt-bundle.json     the index: the format version, and every file's size and BLAKE3 hash
//! ├── omnirt-signature.json  optional Ed25519 signature over the index digest
//! ├── app.toml
//! └── hello.wasm             the entry named in app.toml
//! ```
//!
//! The index always comes first, followed optionally by `omnirt-signature.json` for signed
//! bundles, and then the files in order of their paths. Every tar header is written the
//! same way (mode 0644, owner 0, time 0), and format 2 uses fixed single-threaded zstd
//! settings (level 3), so packing the same app twice gives the same bytes. The bundle's
//! [`Digest`] is always the BLAKE3 hash of the canonical format 1 index JSON, so it stays
//! identical across format 1, format 2, compression levels, and signing.
//!
//! [`Bundle::read`] detects the container format from the first four bytes, rejects
//! container/index mismatches, bounds zstd decoder memory and decompressed output, and
//! checks every hash, path, and signature before anything is used.
//!
//! The full format is in `docs/application-format.md`.

mod signing;

use std::cell::Cell;
use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::str::FromStr;

use omnirt_manifest::{Manifest, ManifestError};
use serde::{Deserialize, Serialize};

pub use signing::{BundleSignature, PublicKey, SIGNATURE_PATH, SigningKey, parse_trusted_keys};

/// The uncompressed bundle format version (format 1).
pub const FORMAT_VERSION: u32 = 1;
/// The zstd-compressed bundle format version (format 2).
pub const FORMAT_VERSION_V2: u32 = 2;
/// The name of the index, the first file in every bundle.
pub const INDEX_PATH: &str = "omnirt-bundle.json";
/// The name of the manifest inside a bundle.
pub const MANIFEST_PATH: &str = "app.toml";
/// The most bytes of files a bundle may hold.
pub const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const ZSTD_LEVEL: i32 = 3;
const ZSTD_WINDOW_LOG_MAX: u32 = 26;
const MAX_INDEX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: u64 = 16 * 1024;
const TAR_ENTRY_OVERHEAD_BYTES: u64 = 1024;
const TAR_EOF_BYTES: u64 = 1024;

/// The container format of a `.omni` bundle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum BundleFormat {
    /// Uncompressed deterministic tar archive.
    #[default]
    V1 = FORMAT_VERSION,
    /// Deterministic tar archive compressed with zstd (level 3, single-threaded).
    V2 = FORMAT_VERSION_V2,
}

impl BundleFormat {
    /// The numeric format version stored in `omnirt-bundle.json`.
    pub fn version(self) -> u32 {
        self as u32
    }
}

impl fmt::Display for BundleFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.version())
    }
}

impl TryFrom<u32> for BundleFormat {
    type Error = BundleError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            FORMAT_VERSION => Ok(Self::V1),
            FORMAT_VERSION_V2 => Ok(Self::V2),
            other => Err(invalid(format!(
                "unsupported bundle format {other}; expected 1 or 2"
            ))),
        }
    }
}

impl FromStr for BundleFormat {
    type Err = BundleError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "1" => Ok(Self::V1),
            "2" => Ok(Self::V2),
            other => Err(invalid(format!(
                "unsupported bundle format `{other}`; expected 1 or 2"
            ))),
        }
    }
}

/// Why a bundle couldn't be made, read, signed or unpacked.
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
    /// The bundle's Ed25519 signature is invalid or does not match the bundle contents.
    #[error("invalid bundle signature: {0}")]
    InvalidSignature(String),
    /// A public or private signing key is invalid.
    #[error("invalid key: {0}")]
    InvalidKey(String),
    /// `app.toml` is invalid.
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// The entry named in `app.toml` is missing.
    #[error("app.toml names `{0}` as the entry, but it's not in the app")]
    NoEntry(String),
    /// Compressing a format 2 bundle failed.
    #[error("couldn't compress bundle: {0}")]
    Compression(#[source] io::Error),
}

fn invalid(message: impl fmt::Display) -> BundleError {
    BundleError::Invalid(message.to_string())
}

/// The BLAKE3 hash that identifies a bundle's contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest(blake3::Hash);

impl Digest {
    /// The raw 32-byte BLAKE3 digest.
    pub fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }
}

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

/// A checked app: its manifest, every file, an optional verified signature, and the
/// bundle format it was read from (if read from a `.omni` archive), held in memory.
#[derive(Clone, Debug)]
pub struct Bundle {
    manifest: Manifest,
    files: BTreeMap<String, Vec<u8>>,
    signature: Option<BundleSignature>,
    format: Option<BundleFormat>,
}

impl Bundle {
    /// Collects the manifest, its entry module and any regular files under `assets/`.
    pub fn from_dir(dir: impl AsRef<Path>) -> Result<Self, BundleError> {
        let dir = dir.as_ref();
        let mut total = 0;
        let path = dir.join(MANIFEST_PATH);
        let size = fs::metadata(&path)
            .map_err(|source| file_error(&path, source))?
            .len();
        let manifest_bytes = read_app_file(&path, size, &mut total)?;
        let manifest = Manifest::from_slice(&manifest_bytes)?;
        check_path(&manifest.entry)?;
        let mut files = BTreeMap::from([(MANIFEST_PATH.to_owned(), manifest_bytes)]);

        collect_folder(dir, "assets", &mut files, &mut total)?;
        if let Entry::Vacant(entry) = files.entry(manifest.entry) {
            let path = dir.join(entry.key());
            let size = fs::metadata(&path)
                .ok()
                .filter(fs::Metadata::is_file)
                .ok_or_else(|| BundleError::NoEntry(entry.key().clone()))?
                .len();
            let bytes = read_app_file(&path, size, &mut total)?;
            entry.insert(bytes);
        }
        Self::from_files(files)
    }

    /// Makes a bundle from files already in memory, keyed by their path in the bundle.
    pub fn from_files(files: BTreeMap<String, Vec<u8>>) -> Result<Self, BundleError> {
        Self::from_files_with_limit(files, MAX_BUNDLE_BYTES)
    }

    fn from_files_with_limit(
        files: BTreeMap<String, Vec<u8>>,
        max_bundle_bytes: u64,
    ) -> Result<Self, BundleError> {
        for path in files.keys() {
            check_path(path)?;
            // No folder can hold both `a` and `a/b`, so the bundle couldn't be unpacked.
            for (at, _) in path.match_indices('/') {
                let folder = &path[..at];
                if files.contains_key(folder) {
                    return Err(invalid(format!(
                        "`{folder}` is a file, but `{path}` needs it to be a folder"
                    )));
                }
            }
        }
        let total: u64 = files.values().map(|data| data.len() as u64).sum();
        if total > max_bundle_bytes {
            return Err(invalid(format!(
                "it holds {total} bytes of files; the most is {max_bundle_bytes}"
            )));
        }
        let manifest_bytes = files
            .get(MANIFEST_PATH)
            .ok_or_else(|| invalid("there is no app.toml"))?;
        let manifest = Manifest::from_slice(manifest_bytes)?;
        if !files.contains_key(&manifest.entry) {
            return Err(BundleError::NoEntry(manifest.entry));
        }
        Ok(Self {
            manifest,
            files,
            signature: None,
            format: None,
        })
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

    /// The verified Ed25519 signature attached to this bundle, if it is signed.
    pub fn signature(&self) -> Option<&BundleSignature> {
        self.signature.as_ref()
    }

    /// The public key that signed this bundle, if it is signed.
    pub fn signer(&self) -> Option<PublicKey> {
        self.signature.as_ref().map(BundleSignature::public_key)
    }

    /// The container format this bundle was read from, or `None` when built from a folder
    /// or files in memory.
    pub fn format(&self) -> Option<BundleFormat> {
        self.format
    }

    /// Returns a signed copy of this bundle using `key`. The bundle's [`Digest`] and
    /// detected [`BundleFormat`] are unchanged.
    pub fn sign(&self, key: &SigningKey) -> Self {
        let mut signed = self.clone();
        signed.signature = Some(BundleSignature::sign(self.digest(), key));
        signed
    }

    /// The file name a bundle of this app should have, e.g. `hello_world-0.1.0.omni`.
    pub fn file_name(&self) -> String {
        format!("{}-{}.omni", self.manifest.name, self.manifest.version)
    }

    fn index_bytes_for(&self, format: BundleFormat) -> Vec<u8> {
        let index = Index {
            format: format.version(),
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

    fn index_bytes(&self) -> Vec<u8> {
        self.index_bytes_for(BundleFormat::V1)
    }

    /// The hash that identifies this bundle's contents. Always hashes the canonical
    /// format 1 index so the digest stays identical across formats and compression levels.
    pub fn digest(&self) -> Digest {
        Digest(blake3::hash(&self.index_bytes()))
    }

    fn to_tar_bytes(&self, format: BundleFormat) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        // Writing to a Vec can only fail if a path is too long for tar, and
        // `check_path` has already ruled that out.
        let _ = append(&mut builder, INDEX_PATH, &self.index_bytes_for(format));
        if let Some(sig) = &self.signature {
            let _ = append(&mut builder, SIGNATURE_PATH, &sig.to_json_bytes());
        }
        for (path, data) in &self.files {
            let _ = append(&mut builder, path, data);
        }
        builder.into_inner().unwrap_or_default()
    }

    /// The bundle as format 1 bytes. The same files (and signature, if any) always give
    /// the same bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_tar_bytes(BundleFormat::V1)
    }

    /// The bundle encoded in `format`. The same files, format, and signature always give
    /// the same bytes.
    pub fn to_bytes_with_format(&self, format: BundleFormat) -> Result<Vec<u8>, BundleError> {
        let tar_bytes = self.to_tar_bytes(format);
        match format {
            BundleFormat::V1 => Ok(tar_bytes),
            BundleFormat::V2 => {
                encode_zstd(&tar_bytes, ZSTD_LEVEL).map_err(BundleError::Compression)
            }
        }
    }

    /// Writes the bundle to `path` using format 1.
    pub fn write_to_path(&self, path: impl AsRef<Path>) -> Result<(), BundleError> {
        self.write_to_path_with_format(path, BundleFormat::V1)
    }

    /// Writes the bundle to `path` using `format`.
    pub fn write_to_path_with_format(
        &self,
        path: impl AsRef<Path>,
        format: BundleFormat,
    ) -> Result<(), BundleError> {
        let path = path.as_ref();
        let bytes = self.to_bytes_with_format(format)?;
        fs::write(path, bytes).map_err(|source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Reads and checks a format 1 or format 2 bundle, including its signature if present.
    pub fn read(input: impl Read) -> Result<Self, BundleError> {
        Self::read_with_limits(input, MAX_BUNDLE_BYTES, MAX_INDEX_BYTES)
    }

    fn read_with_limits(
        mut input: impl Read,
        max_bundle_bytes: u64,
        max_index_bytes: u64,
    ) -> Result<Self, BundleError> {
        let prefix = read_prefix(&mut input)?;
        if prefix.is_empty() {
            return Err(invalid("the archive is empty"));
        }
        let container_format = if prefix.as_slice() == ZSTD_MAGIC {
            BundleFormat::V2
        } else {
            BundleFormat::V1
        };
        let chained = io::Cursor::new(prefix).chain(input);
        let stream_limit = Rc::new(Cell::new(
            max_index_bytes.saturating_add(TAR_ENTRY_OVERHEAD_BYTES),
        ));
        match container_format {
            BundleFormat::V2 => {
                let mut decoder = zstd::stream::read::Decoder::new(chained).map_err(invalid)?;
                decoder
                    .window_log_max(ZSTD_WINDOW_LOG_MAX)
                    .map_err(invalid)?;
                read_tar_archive(
                    BoundedReader::new(decoder, Rc::clone(&stream_limit)),
                    container_format,
                    max_bundle_bytes,
                    max_index_bytes,
                    stream_limit,
                )
            }
            BundleFormat::V1 => read_tar_archive(
                BoundedReader::new(chained, Rc::clone(&stream_limit)),
                container_format,
                max_bundle_bytes,
                max_index_bytes,
                stream_limit,
            ),
        }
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

fn file_error(path: &Path, source: io::Error) -> BundleError {
    BundleError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn read_app_file(path: &Path, size: u64, total: &mut u64) -> Result<Vec<u8>, BundleError> {
    let remaining = MAX_BUNDLE_BYTES - *total;
    let too_large = || {
        invalid(format!(
            "including {} exceeds the {MAX_BUNDLE_BYTES}-byte bundle limit",
            path.display()
        ))
    };
    if size > remaining {
        return Err(too_large());
    }
    let file = fs::File::open(path).map_err(|source| file_error(path, source))?;
    let mut bytes = Vec::new();
    // A file can grow between checking its size and reading it.
    file.take(remaining + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| file_error(path, source))?;
    if bytes.len() as u64 > remaining {
        return Err(too_large());
    }
    *total += bytes.len() as u64;
    Ok(bytes)
}

fn folder_file_type(path: &Path, metadata: &fs::Metadata) -> Result<fs::FileType, BundleError> {
    let kind = metadata.file_type();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        // FILE_ATTRIBUTE_REPARSE_POINT covers junctions and other reparse points.
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid(format!(
                "{} is a link or reparse point",
                path.display()
            )));
        }
    }
    if !kind.is_file() && !kind.is_dir() {
        return Err(invalid(format!(
            "{} must be a regular file or directory without links",
            path.display()
        )));
    }
    Ok(kind)
}

fn collect_folder(
    app: &Path,
    folder: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    total: &mut u64,
) -> Result<(), BundleError> {
    let root = app.join(folder);
    let metadata = match fs::symlink_metadata(&root) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => return Err(file_error(&root, source)),
    };
    if !folder_file_type(&root, &metadata)?.is_dir() {
        return Err(invalid(format!("{} must be a directory", root.display())));
    }

    let mut pending = vec![(root, folder.to_owned())];
    while let Some((dir, prefix)) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|source| file_error(&dir, source))?;
        for entry in entries {
            let entry = entry.map_err(|source| file_error(&dir, source))?;
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_str().filter(|name| !name.contains(['\\', ':']));
            let name = name.ok_or_else(|| invalid(format!("invalid bundle filename: {path:?}")))?;
            let bundle_path = format!("{prefix}/{name}");
            let metadata =
                fs::symlink_metadata(&path).map_err(|source| file_error(&path, source))?;
            if folder_file_type(&path, &metadata)?.is_dir() {
                pending.push((path, bundle_path));
            } else {
                check_path(&bundle_path)?;
                let bytes = read_app_file(&path, metadata.len(), total)?;
                files.insert(bundle_path, bytes);
            }
        }
    }
    Ok(())
}

/// Paths must stay inside the bundle and fit the USTAR header used to write it.
fn check_path(path: &str) -> Result<(), BundleError> {
    let bad = path.is_empty()
        || path.len() > 255
        || path == INDEX_PATH
        || path == SIGNATURE_PATH
        || path.starts_with('/')
        || path.contains(['\\', ':', '\0'])
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        Err(invalid(format!("the path `{path}` is not allowed")))
    } else {
        tar::Header::new_ustar().set_path(path).map_err(|error| {
            invalid(format!(
                "the path `{path}` cannot fit in a USTAR header: {error}"
            ))
        })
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

/// Reads one entry, refusing anything that exceeds `limit` before or while reading it.
fn read_entry_bounded<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    limit: u64,
    label: &str,
) -> Result<Vec<u8>, BundleError> {
    let size = entry.header().size().map_err(invalid)?;
    if size > limit {
        return Err(invalid(format!(
            "`{label}` is {size} bytes, which exceeds the {limit}-byte limit"
        )));
    }
    let mut data = Vec::new();
    entry
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)
        .map_err(invalid)?;
    if data.len() as u64 > limit {
        return Err(invalid(format!("`{label}` exceeds the {limit}-byte limit")));
    }
    Ok(data)
}

/// Reads up to 4 bytes to detect whether a stream starts with the zstd frame magic.
fn read_prefix(input: &mut impl Read) -> Result<Vec<u8>, BundleError> {
    let mut prefix = Vec::with_capacity(ZSTD_MAGIC.len());
    let mut buf = [0u8; 4];
    while prefix.len() < ZSTD_MAGIC.len() {
        let read = input.read(&mut buf[prefix.len()..]).map_err(invalid)?;
        if read == 0 {
            break;
        }
        prefix.extend_from_slice(&buf[prefix.len()..prefix.len() + read]);
    }
    Ok(prefix)
}

/// Wraps a reader and errors immediately if the stream produces more than the current `limit`.
struct BoundedReader<R> {
    inner: R,
    read_bytes: u64,
    limit: Rc<Cell<u64>>,
}

impl<R> BoundedReader<R> {
    fn new(inner: R, limit: Rc<Cell<u64>>) -> Self {
        Self {
            inner,
            read_bytes: 0,
            limit,
        }
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let limit = self.limit.get();
        let remaining = limit.saturating_sub(self.read_bytes);
        if remaining == 0 {
            let mut probe = [0u8; 1];
            if self.inner.read(&mut probe)? == 0 {
                return Ok(0);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("decompressed bundle exceeds the {limit}-byte limit"),
            ));
        }
        let max_read = (buf.len() as u64).min(remaining) as usize;
        let n = self.inner.read(&mut buf[..max_read])?;
        self.read_bytes += n as u64;
        Ok(n)
    }
}

fn read_tar_archive<R: Read>(
    input: R,
    container_format: BundleFormat,
    max_bundle_bytes: u64,
    max_index_bytes: u64,
    stream_limit: Rc<Cell<u64>>,
) -> Result<Bundle, BundleError> {
    let mut archive = tar::Archive::new(input);
    let mut entries = archive.entries().map_err(invalid)?;

    let mut first = entries
        .next()
        .ok_or_else(|| invalid("the archive is empty"))?
        .map_err(invalid)?;
    if entry_path(&first)? != INDEX_PATH {
        return Err(invalid(format!("the first file must be {INDEX_PATH}")));
    }
    let raw_index = read_entry_bounded(&mut first, max_index_bytes, INDEX_PATH)?;
    let index: Index = serde_json::from_slice(&raw_index)
        .map_err(|e| invalid(format!("{INDEX_PATH} can't be read: {e}")))?;

    match (container_format, index.format) {
        (BundleFormat::V1, FORMAT_VERSION) | (BundleFormat::V2, FORMAT_VERSION_V2) => {}
        (BundleFormat::V2, FORMAT_VERSION) => {
            return Err(invalid(
                "the bundle is zstd-compressed (format 2), but its index declares format 1",
            ));
        }
        (BundleFormat::V1, FORMAT_VERSION_V2) => {
            return Err(invalid(
                "the bundle is uncompressed (format 1), but its index declares format 2",
            ));
        }
        (_, other) => {
            return Err(invalid(format!(
                "it uses format {other}, but this omnirt reads formats {FORMAT_VERSION} and {FORMAT_VERSION_V2}"
            )));
        }
    }

    let mut expected = BTreeMap::new();
    let mut total_declared: u64 = 0;
    for entry in index.files {
        total_declared = total_declared
            .checked_add(entry.size)
            .ok_or_else(|| invalid("declared file sizes overflow the bundle limit"))?;
        if total_declared > max_bundle_bytes {
            return Err(invalid(format!(
                "declared files total {total_declared} bytes, which exceeds the {max_bundle_bytes}-byte bundle limit"
            )));
        }
        let path = entry.path.clone();
        if expected.insert(path.clone(), entry).is_some() {
            return Err(invalid(format!(
                "`{path}` appears more than once in {INDEX_PATH}"
            )));
        }
    }

    let index_tar_bytes = (raw_index.len() as u64).saturating_add(TAR_ENTRY_OVERHEAD_BYTES);
    let sig_tar_bytes = MAX_SIGNATURE_BYTES.saturating_add(TAR_ENTRY_OVERHEAD_BYTES);
    let files_tar_bytes = total_declared
        .saturating_add((expected.len() as u64).saturating_mul(TAR_ENTRY_OVERHEAD_BYTES));
    let dynamic_limit = index_tar_bytes
        .saturating_add(sig_tar_bytes)
        .saturating_add(files_tar_bytes)
        .saturating_add(TAR_EOF_BYTES);
    stream_limit.set(dynamic_limit);

    let mut signature = None;
    let mut files = BTreeMap::new();
    let mut running_total: u64 = 0;
    for (idx, entry) in entries.enumerate() {
        let mut entry = entry.map_err(invalid)?;
        let path = entry_path(&entry)?;
        if path == SIGNATURE_PATH {
            if idx != 0 || signature.is_some() {
                return Err(invalid(format!(
                    "{SIGNATURE_PATH} must appear at most once, right after {INDEX_PATH}"
                )));
            }
            let data = read_entry_bounded(&mut entry, MAX_SIGNATURE_BYTES, SIGNATURE_PATH)?;
            let sig = BundleSignature::from_json_bytes(&data)?;
            signature = Some(sig);
            continue;
        }
        // Removing it means a second copy of the same path is refused too.
        let listed = expected.remove(&path).ok_or_else(|| {
            invalid(format!(
                "`{path}` is not listed in the index, or appears twice"
            ))
        })?;
        let remaining = max_bundle_bytes.saturating_sub(running_total);
        let data = read_entry_bounded(&mut entry, remaining, &path)?;
        running_total += data.len() as u64;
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
    let mut bundle = Bundle::from_files_with_limit(files, max_bundle_bytes)?;
    bundle.format = Some(container_format);
    if let Some(sig) = &signature {
        sig.verify(bundle.digest())?;
    }
    bundle.signature = signature;
    Ok(bundle)
}

fn encode_zstd(tar_bytes: &[u8], level: i32) -> io::Result<Vec<u8>> {
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), level)?;
    encoder.set_pledged_src_size(Some(tar_bytes.len() as u64))?;
    encoder.write_all(tar_bytes)?;
    encoder.finish()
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

    const MANIFEST: &str = "manifest_version = 1\n[app]\nname = \"hello_world\"\nversion = \"0.1.0\"\n[execution]\nentry = \"hello.wasm\"\n";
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
        assert_eq!(original.file_name(), "hello_world-0.1.0.omni");
        assert_eq!(original.signer(), None);

        let read = Bundle::read(original.to_bytes().as_slice()).unwrap();
        assert_eq!(read.files(), original.files());
        assert_eq!(read.digest(), original.digest());
        assert_eq!(read.signer(), None);

        let dir = tempfile::tempdir().unwrap();
        read.extract_to(dir.path()).unwrap();
        assert_eq!(
            Bundle::from_dir(dir.path()).unwrap().digest(),
            original.digest()
        );
        assert!(read.extract_to(dir.path()).is_err(), "never overwrites");
    }

    #[test]
    fn signs_and_verifies_a_bundle_preserving_its_digest() {
        let key = SigningKey::generate();
        let unsigned = bundle();
        let signed = unsigned.sign(&key);

        assert_eq!(signed.digest(), unsigned.digest());
        assert_eq!(signed.signer(), Some(key.public_key()));
        assert_eq!(signed.to_bytes(), unsigned.sign(&key).to_bytes());

        let read = Bundle::read(signed.to_bytes().as_slice()).unwrap();
        assert_eq!(read.digest(), unsigned.digest());
        assert_eq!(read.signer(), Some(key.public_key()));
        assert_eq!(read.files(), unsigned.files());
    }

    #[test]
    fn refuses_tampered_file_index_or_signature() {
        let key = SigningKey::generate();
        let other_key = SigningKey::generate();
        let original = bundle();
        let signed = original.sign(&key);
        let index = original.index_bytes();
        let sig_bytes = signed.signature().unwrap().to_json_bytes();

        // 1. Tamper with an app file.
        let mut bad_wasm = WASM.to_vec();
        bad_wasm[0] ^= 0xff;
        let tampered_file = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (SIGNATURE_PATH, sig_bytes.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", bad_wasm.as_slice()),
        ]);
        assert!(matches!(
            Bundle::read(tampered_file.as_slice()),
            Err(BundleError::HashMismatch(_))
        ));

        // 2. Tamper with the index (re-hashed file, old signature).
        let mut modified_bundle_files = original.files().clone();
        modified_bundle_files.insert("hello.wasm".to_owned(), bad_wasm.clone());
        let new_index = Bundle::from_files(modified_bundle_files)
            .unwrap()
            .index_bytes();
        let tampered_index = raw_tar(&[
            (INDEX_PATH, new_index.as_slice()),
            (SIGNATURE_PATH, sig_bytes.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", bad_wasm.as_slice()),
        ]);
        assert!(matches!(
            Bundle::read(tampered_index.as_slice()),
            Err(BundleError::InvalidSignature(_))
        ));

        // 3. Tamper with a byte in the signature JSON (flip a hex digit).
        let mut bad_sig_str = String::from_utf8(sig_bytes.clone()).unwrap();
        let sig_pos = bad_sig_str.rfind("\"signature\":\"").unwrap() + "\"signature\":\"".len();
        let flipped = if bad_sig_str.as_bytes()[sig_pos] == b'0' {
            "1"
        } else {
            "0"
        };
        bad_sig_str.replace_range(sig_pos..sig_pos + 1, flipped);
        let tampered_sig = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (SIGNATURE_PATH, bad_sig_str.as_bytes()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
        ]);
        assert!(matches!(
            Bundle::read(tampered_sig.as_slice()),
            Err(BundleError::InvalidSignature(_))
        ));

        // 4. Swap public key in signature JSON for another valid key.
        let swapped_sig_str = String::from_utf8(sig_bytes.clone())
            .unwrap()
            .replace(&key.public_key().to_hex(), &other_key.public_key().to_hex());
        let swapped_key = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (SIGNATURE_PATH, swapped_sig_str.as_bytes()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
        ]);
        assert!(matches!(
            Bundle::read(swapped_key.as_slice()),
            Err(BundleError::InvalidSignature(_))
        ));

        // 5. Put signature in the wrong position (after app files).
        let wrong_pos = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
            (SIGNATURE_PATH, sig_bytes.as_slice()),
        ]);
        assert!(matches!(
            Bundle::read(wrong_pos.as_slice()),
            Err(BundleError::Invalid(_))
        ));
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
        for path in [
            "../evil.wasm",
            "/etc/passwd",
            "a/../../evil",
            "a\\b",
            SIGNATURE_PATH,
        ] {
            let mut files = bundle().files().clone();
            files.insert(path.to_owned(), b"x".to_vec());
            assert!(Bundle::from_files(files).is_err(), "{path}");
        }
    }

    #[test]
    fn refuses_a_path_that_is_both_a_file_and_a_folder() {
        for (file, inside) in [
            ("assets/menu", "assets/menu/sunday.txt"),
            ("assets", "assets/a/b/c.txt"),
        ] {
            let mut files = bundle().files().clone();
            files.insert(file.to_owned(), b"x".to_vec());
            files.insert(inside.to_owned(), b"y".to_vec());

            // Packed by hand, as `from_files` would refuse it.
            let bytes = Bundle {
                files: files.clone(),
                ..bundle()
            }
            .to_bytes();
            let error = Bundle::read(bytes.as_slice()).unwrap_err().to_string();
            assert!(
                error.contains(&format!("`{file}`")) && error.contains(inside),
                "{error}"
            );
            assert!(Bundle::from_files(files).is_err(), "{file}");
        }

        // Only the same name clashes, not one that starts the same way.
        let mut files = bundle().files().clone();
        files.insert("assets/menu.txt".to_owned(), b"x".to_vec());
        files.insert("assets/menu/sunday.txt".to_owned(), b"y".to_vec());
        let dir = tempfile::tempdir().unwrap();
        Bundle::from_files(files)
            .unwrap()
            .extract_to(dir.path())
            .unwrap();
    }

    #[test]
    fn packs_nested_and_hidden_assets_in_path_order() {
        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("assets/nested/deep")).unwrap();
        fs::create_dir(dir.path().join("assets/empty")).unwrap();
        fs::write(dir.path().join("assets/nested/deep/words.txt"), b"one two").unwrap();
        fs::write(dir.path().join("assets/.hidden"), b"hidden").unwrap();

        let packed = Bundle::from_dir(dir.path()).unwrap();
        let paths: Vec<_> = packed.files().keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "app.toml",
                "assets/.hidden",
                "assets/nested/deep/words.txt",
                "hello.wasm"
            ]
        );
        assert_eq!(packed.files()["assets/nested/deep/words.txt"], b"one two");
        assert_eq!(packed.files()["assets/.hidden"], b"hidden");
        let bytes = packed.to_bytes();
        assert_eq!(Bundle::from_dir(dir.path()).unwrap().to_bytes(), bytes);
        let unpacked = Bundle::read(bytes.as_slice()).unwrap();
        assert_eq!(unpacked.files(), packed.files());
        assert_eq!(unpacked.digest(), packed.digest());
    }

    #[test]
    fn packs_an_entry_under_assets_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("assets")).unwrap();
        fs::write(
            dir.path().join(MANIFEST_PATH),
            MANIFEST.replace("hello.wasm", "assets/hello.wasm"),
        )
        .unwrap();
        fs::write(dir.path().join("assets/hello.wasm"), WASM).unwrap();

        let packed = Bundle::from_dir(dir.path()).unwrap();
        assert_eq!(packed.files().len(), 2);
        assert_eq!(packed.wasm(), WASM);
    }

    #[test]
    fn refuses_assets_when_it_is_a_file() {
        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::write(dir.path().join("assets"), b"file").unwrap();
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(error.contains("assets must be a directory"), "{error}");
    }

    #[test]
    fn refuses_paths_that_do_not_fit_ustar() {
        let mut files = bundle().files().clone();
        let path = format!("assets/{}", "a".repeat(101));
        files.insert(path.clone(), vec![]);
        let error = Bundle::from_files(files).unwrap_err().to_string();
        assert!(error.contains(&path) && error.contains("USTAR"), "{error}");
    }

    #[test]
    fn refuses_a_file_that_would_exceed_the_total_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::create_dir(dir.path().join("assets")).unwrap();
        let path = dir.path().join("assets/large.bin");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BUNDLE_BYTES)
            .unwrap();

        // The asset fits by itself, but not alongside the manifest and entry.
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(
            error.contains("large.bin") && error.contains("bundle limit"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_at_the_assets_root_and_in_nested_folders() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::write(target.path().join("words.txt"), b"outside").unwrap();
        let assets = dir.path().join("assets");
        symlink(target.path(), &assets).unwrap();
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(
            error.contains("assets") && error.contains("links"),
            "{error}"
        );

        fs::remove_file(&assets).unwrap();
        fs::create_dir_all(assets.join("nested")).unwrap();
        symlink(target.path().join("words.txt"), assets.join("nested/link")).unwrap();
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(
            error.contains("nested/link") && error.contains("links"),
            "{error}"
        );
    }

    #[test]
    fn format_2_is_smaller_deterministic_and_round_trips() {
        let mut files = bundle().files().clone();
        files.insert("hello.wasm".to_owned(), vec![0u8; 64 * 1024]);
        let original = Bundle::from_files(files).unwrap();
        assert_eq!(original.format(), None);

        let v1_bytes = original.to_bytes();
        let v2_bytes = original.to_bytes_with_format(BundleFormat::V2).unwrap();
        let v2_bytes_again = original.to_bytes_with_format(BundleFormat::V2).unwrap();

        assert_eq!(&v2_bytes[..4], &ZSTD_MAGIC);
        assert_eq!(v2_bytes, v2_bytes_again, "format 2 must be deterministic");
        assert!(
            v2_bytes.len() < v1_bytes.len(),
            "format 2 ({}) should be smaller than format 1 ({})",
            v2_bytes.len(),
            v1_bytes.len()
        );

        let read_v1 = Bundle::read(v1_bytes.as_slice()).unwrap();
        let read_v2 = Bundle::read(v2_bytes.as_slice()).unwrap();
        assert_eq!(read_v1.format(), Some(BundleFormat::V1));
        assert_eq!(read_v2.format(), Some(BundleFormat::V2));
        assert_eq!(read_v2.files(), original.files());
        assert_eq!(read_v2.digest(), original.digest());
        assert_eq!(read_v1.digest(), read_v2.digest());
    }

    #[test]
    fn digest_matches_across_formats_and_compression_levels() {
        let mut files = bundle().files().clone();
        files.insert("hello.wasm".to_owned(), b"\0asm\x01\0\0\0".repeat(1024));
        let original = Bundle::from_files(files).unwrap();
        let known_v1_digest = original.digest();

        let v1_bytes = original.to_bytes_with_format(BundleFormat::V1).unwrap();
        assert_eq!(
            Bundle::read(v1_bytes.as_slice()).unwrap().digest(),
            known_v1_digest
        );

        let v2_tar = original.to_tar_bytes(BundleFormat::V2);
        for level in [1, 3, 10] {
            let compressed = encode_zstd(&v2_tar, level).unwrap();
            let parsed = Bundle::read(compressed.as_slice()).unwrap();
            assert_eq!(parsed.format(), Some(BundleFormat::V2));
            assert_eq!(
                parsed.digest(),
                known_v1_digest,
                "digest changed at zstd level {level}"
            );
        }
    }

    #[test]
    fn signed_format_2_bundle_verifies_and_preserves_format_and_digest() {
        let key = SigningKey::generate();
        let unsigned = bundle();
        let signed = unsigned.sign(&key);

        let bytes = signed.to_bytes_with_format(BundleFormat::V2).unwrap();
        assert_eq!(&bytes[..4], &ZSTD_MAGIC);

        let read = Bundle::read(bytes.as_slice()).unwrap();
        assert_eq!(read.format(), Some(BundleFormat::V2));
        assert_eq!(read.digest(), unsigned.digest());
        assert_eq!(read.signer(), Some(key.public_key()));
        assert_eq!(read.files(), unsigned.files());
    }

    #[test]
    fn refuses_container_and_index_format_mismatches() {
        let original = bundle();

        // zstd container carrying a format 1 index
        let v1_tar = original.to_tar_bytes(BundleFormat::V1);
        let compressed_v1 = encode_zstd(&v1_tar, ZSTD_LEVEL).unwrap();
        let err = Bundle::read(compressed_v1.as_slice())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("format 2") && err.contains("format 1"),
            "{err}"
        );

        // uncompressed tar carrying a format 2 index
        let v2_tar = original.to_tar_bytes(BundleFormat::V2);
        let err = Bundle::read(v2_tar.as_slice()).unwrap_err().to_string();
        assert!(
            err.contains("format 1") && err.contains("format 2"),
            "{err}"
        );

        // unsupported format 3
        let index_v3 = br#"{"format":3,"files":[]}"#;
        let v3_tar = raw_tar(&[(INDEX_PATH, index_v3.as_slice())]);
        let err = Bundle::read(v3_tar.as_slice()).unwrap_err().to_string();
        assert!(err.contains("format 3"), "{err}");
    }

    #[test]
    fn refuses_zip_bomb_and_oversized_declared_totals_quickly() {
        // 1. Decompressed stream exceeds bounded reader limit.
        let mut files = bundle().files().clone();
        files.insert("hello.wasm".to_owned(), vec![0u8; 2 * 1024 * 1024]);
        let huge = Bundle::from_files(files).unwrap();
        let bomb = huge.to_bytes_with_format(BundleFormat::V2).unwrap();
        assert!(
            bomb.len() < 8 * 1024,
            "bomb should compress small: {}",
            bomb.len()
        );

        let err = Bundle::read_with_limits(bomb.as_slice(), 4 * 1024, MAX_INDEX_BYTES)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("exceeds") || err.contains("limit"),
            "unexpected zip-bomb error: {err}"
        );

        // 2. Small valid index, followed by enough small entries to exceed the dynamic stream limit
        //    so BoundedReader aborts streaming decompression before unpacking everything.
        let small_index = serde_json::to_vec(&Index {
            format: FORMAT_VERSION_V2,
            files: vec![],
        })
        .unwrap();
        let mut bomb_builder = tar::Builder::new(Vec::new());
        let mut idx_header = tar::Header::new_ustar();
        idx_header.set_path(INDEX_PATH).unwrap();
        idx_header.set_size(small_index.len() as u64);
        idx_header.set_entry_type(tar::EntryType::Regular);
        idx_header.set_cksum();
        bomb_builder
            .append(&idx_header, small_index.as_slice())
            .unwrap();
        let payload = vec![b'A'; 4096];
        for i in 0..32 {
            let mut h = tar::Header::new_ustar();
            h.set_path(format!("f{i}.bin")).unwrap();
            h.set_size(payload.len() as u64);
            h.set_entry_type(tar::EntryType::Regular);
            h.set_cksum();
            bomb_builder.append(&h, payload.as_slice()).unwrap();
        }
        let compressed_stream_bomb =
            encode_zstd(&bomb_builder.into_inner().unwrap(), ZSTD_LEVEL).unwrap();
        let err =
            Bundle::read_with_limits(compressed_stream_bomb.as_slice(), 4 * 1024, MAX_INDEX_BYTES)
                .unwrap_err()
                .to_string();
        assert!(
            err.contains("exceeds") || err.contains("not listed"),
            "unexpected stream-bomb error: {err}"
        );

        // 2b. Verify BoundedReader stops immediately past its byte cap on a raw zstd bomb.
        let raw_bomb = encode_zstd(&vec![0u8; 2 * 1024 * 1024], ZSTD_LEVEL).unwrap();
        assert!(raw_bomb.len() < 4 * 1024);
        let decoder = zstd::stream::read::Decoder::new(raw_bomb.as_slice()).unwrap();
        let mut bounded = BoundedReader::new(decoder, Rc::new(Cell::new(8 * 1024)));
        let mut sink = Vec::new();
        let err = bounded.read_to_end(&mut sink).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(
            err.to_string().contains("exceeds the 8192-byte limit"),
            "{err}"
        );
        assert_eq!(sink.len(), 8 * 1024);

        // 3. Upfront declared total exceeds max_bundle_bytes before unpacking files.
        let over_declared = serde_json::to_vec(&Index {
            format: FORMAT_VERSION_V2,
            files: vec![IndexEntry {
                path: "hello.wasm".to_owned(),
                size: MAX_BUNDLE_BYTES + 1,
                blake3: blake3::hash(b"").to_hex().to_string(),
            }],
        })
        .unwrap();
        let over_tar = encode_zstd(
            &raw_tar(&[(INDEX_PATH, over_declared.as_slice())]),
            ZSTD_LEVEL,
        )
        .unwrap();
        let err = Bundle::read(over_tar.as_slice()).unwrap_err().to_string();
        assert!(err.contains("declared files total"), "{err}");

        // 4. Oversized index rejected before full read.
        let big_index_tar = encode_zstd(
            &raw_tar(&[(
                INDEX_PATH,
                vec![b' '; (MAX_INDEX_BYTES + 1024) as usize].as_slice(),
            )]),
            ZSTD_LEVEL,
        )
        .unwrap();
        let err = Bundle::read(big_index_tar.as_slice())
            .unwrap_err()
            .to_string();
        assert!(err.contains(INDEX_PATH) && err.contains("exceeds"), "{err}");
    }

    #[test]
    fn reads_bundles_with_many_small_files_in_format_1_and_2() {
        let mut files = bundle().files().clone();
        // 3,073 bytes gives worst-case 511-byte tar padding per file.
        let payload = vec![b'x'; 3073];
        for i in 0..20_000 {
            files.insert(format!("assets/f{i:05}.bin"), payload.clone());
        }
        let original = Bundle::from_files(files).unwrap();
        let expected_digest = original.digest();

        let v1_bytes = original.to_bytes();
        assert!(
            v1_bytes.len() > 75_497_472,
            "expected TAR size > old 75,497,472-byte limit, got {}",
            v1_bytes.len()
        );
        let read_v1 = Bundle::read(v1_bytes.as_slice()).unwrap();
        assert_eq!(read_v1.format(), Some(BundleFormat::V1));
        assert_eq!(read_v1.digest(), expected_digest);
        assert_eq!(read_v1.files().len(), 20_002);

        let v2_bytes = original.to_bytes_with_format(BundleFormat::V2).unwrap();
        let read_v2 = Bundle::read(v2_bytes.as_slice()).unwrap();
        assert_eq!(read_v2.format(), Some(BundleFormat::V2));
        assert_eq!(read_v2.digest(), expected_digest);
        assert_eq!(read_v2.files().len(), 20_002);
    }

    #[test]
    fn refuses_duplicate_paths_in_index() {
        let index = serde_json::to_vec(&Index {
            format: FORMAT_VERSION,
            files: vec![
                IndexEntry {
                    path: "hello.wasm".to_owned(),
                    size: WASM.len() as u64,
                    blake3: blake3::hash(WASM).to_hex().to_string(),
                },
                IndexEntry {
                    path: "hello.wasm".to_owned(),
                    size: WASM.len() as u64,
                    blake3: blake3::hash(WASM).to_hex().to_string(),
                },
            ],
        })
        .unwrap();
        let tar = raw_tar(&[(INDEX_PATH, index.as_slice())]);
        let err = Bundle::read(tar.as_slice()).unwrap_err().to_string();
        assert!(
            err.contains("hello.wasm") && err.contains("more than once"),
            "{err}"
        );
    }

    #[test]
    fn parses_bundle_format_values() {
        assert_eq!("1".parse::<BundleFormat>().unwrap(), BundleFormat::V1);
        assert_eq!("2".parse::<BundleFormat>().unwrap(), BundleFormat::V2);
        assert_eq!(BundleFormat::try_from(1).unwrap(), BundleFormat::V1);
        assert_eq!(BundleFormat::try_from(2).unwrap(), BundleFormat::V2);
        assert!("3".parse::<BundleFormat>().is_err());
        assert!(BundleFormat::try_from(99).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_invalid_asset_names() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        let assets = dir.path().join("assets");
        fs::create_dir(&assets).unwrap();
        for name in [b"bad:name".as_slice(), b"bad\\name", b"bad\xffname"] {
            let file = assets.join(OsStr::from_bytes(name));
            fs::write(&file, b"words").unwrap();
            let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
            assert!(error.contains(&format!("{file:?}")), "{error}");
            fs::remove_file(file).unwrap();
        }
    }
}
