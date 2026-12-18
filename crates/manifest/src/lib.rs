//! Reads and checks `app.toml`, the file that describes an app.
//!
//! ```toml
//! manifest_version = 1
//!
//! [app]
//! name = "hello-world"
//! version = "0.1.0"
//!
//! [execution]
//! entry = "hello.wasm"
//!
//! [limits]
//! memory_mb = 64
//! timeout_ms = 3000
//!
//! [capabilities]
//! storage = false
//! ```
//!
//! Unknown keys are errors, so a typo such as `memroy_mb` is reported instead of being
//! ignored. The full format is in `docs/application-format.md`.

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::Deserialize;

/// The only `manifest_version` this crate understands.
pub const MANIFEST_VERSION: u32 = 1;

/// The largest `limits.memory_mb`. A wasm32 memory can't grow past 4 GiB.
pub const MAX_MEMORY_MB: u32 = 4096;
/// The largest `limits.timeout_ms`: ten minutes.
pub const MAX_TIMEOUT_MS: u64 = 600_000;

/// Something an app can ask to be allowed to do, beyond computing and logging.
///
/// Asking is not the same as being allowed: the host decides what to grant when it runs
/// the app. See `docs/capability-system.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// Read and write the app's own key-value storage.
    Storage,
}

impl Capability {
    /// Every capability.
    pub const ALL: &'static [Capability] = &[Capability::Storage];

    /// The name used in `app.toml`, on the command line and in messages.
    pub fn name(self) -> &'static str {
        match self {
            Capability::Storage => "storage",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Capability {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Capability::ALL
            .iter()
            .copied()
            .find(|c| c.name() == name)
            .ok_or_else(|| {
                let known: Vec<_> = Capability::ALL.iter().map(|c| c.name()).collect();
                format!(
                    "unknown capability `{name}` (known capabilities: {})",
                    known.join(", ")
                )
            })
    }
}

/// A checked `app.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The app's name. It is also the name of its storage.
    pub name: String,
    /// The app's version.
    pub version: semver::Version,
    /// A one-line description, if given.
    pub description: Option<String>,
    /// Path of the app's WebAssembly module, relative to `app.toml`.
    pub entry: String,
    /// The `[limits]` table, with defaults filled in.
    pub limits: Limits,
    /// What the app asks to be allowed to do.
    pub capabilities: BTreeSet<Capability>,
}

/// The `[limits]` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// The most memory the app may use, in MiB.
    pub memory_mb: u32,
    /// The most time one run may take, in milliseconds.
    pub timeout_ms: u64,
    /// The most fuel one run may use. Fuel is roughly the number of WebAssembly
    /// instructions run.
    pub fuel: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_mb: 64,
            timeout_ms: 3_000,
            fuel: 1_000_000_000,
        }
    }
}

/// Why an `app.toml` couldn't be used.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The file couldn't be read.
    #[error("couldn't read {path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The text is not valid TOML, has unknown keys, or has values of the wrong type.
    #[error("app.toml is not in the expected format: {0}")]
    Syntax(#[from] toml::de::Error),
    /// A value is not allowed.
    #[error("app.toml: `{field}` {message}")]
    Invalid {
        /// The field, e.g. `app.name`.
        field: &'static str,
        /// What is wrong and how to fix it.
        message: String,
    },
}

fn invalid(field: &'static str, message: impl Into<String>) -> ManifestError {
    ManifestError::Invalid {
        field,
        message: message.into(),
    }
}

impl Manifest {
    /// Reads and checks the `app.toml` at `path`.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, ManifestError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| ManifestError::Io {
            path: path.display().to_string(),
            source,
        })?;
        text.parse()
    }

    /// Reads and checks `app.toml` from bytes, e.g. from inside a bundle.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, ManifestError> {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| invalid("app.toml", "is not valid UTF-8 text"))?;
        text.parse()
    }
}

/// `app.toml` exactly as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    manifest_version: Option<u32>,
    app: RawApp,
    execution: RawExecution,
    #[serde(default)]
    limits: Limits,
    #[serde(default)]
    capabilities: RawCapabilities,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawApp {
    name: String,
    version: String,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExecution {
    entry: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawCapabilities {
    #[serde(default)]
    storage: bool,
}

impl FromStr for Manifest {
    type Err = ManifestError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let raw: RawManifest = toml::from_str(text)?;

        match raw.manifest_version {
            Some(MANIFEST_VERSION) => {}
            Some(other) => {
                return Err(invalid(
                    "manifest_version",
                    format!("is {other}, but this openrt only understands {MANIFEST_VERSION}"),
                ));
            }
            None => {
                return Err(invalid(
                    "manifest_version",
                    format!("is missing: add `manifest_version = {MANIFEST_VERSION}` at the top"),
                ));
            }
        }

        check_name(&raw.app.name).map_err(|message| invalid("app.name", message))?;
        let version = semver::Version::parse(&raw.app.version).map_err(|err| {
            invalid(
                "app.version",
                format!("`{}` is not a version like `0.1.0`: {err}", raw.app.version),
            )
        })?;
        check_entry(&raw.execution.entry).map_err(|message| invalid("execution.entry", message))?;

        let limits = raw.limits;
        if limits.memory_mb == 0 || limits.memory_mb > MAX_MEMORY_MB {
            return Err(invalid(
                "limits.memory_mb",
                format!("must be from 1 to {MAX_MEMORY_MB}"),
            ));
        }
        if limits.timeout_ms == 0 || limits.timeout_ms > MAX_TIMEOUT_MS {
            return Err(invalid(
                "limits.timeout_ms",
                format!("must be from 1 to {MAX_TIMEOUT_MS}"),
            ));
        }
        if limits.fuel == 0 {
            return Err(invalid("limits.fuel", "must be at least 1"));
        }

        let mut capabilities = BTreeSet::new();
        if raw.capabilities.storage {
            capabilities.insert(Capability::Storage);
        }

        Ok(Manifest {
            name: raw.app.name,
            version,
            description: raw.app.description,
            entry: raw.execution.entry,
            limits,
            capabilities,
        })
    }
}

/// Checks an app name: 1 to 64 lowercase letters, digits and hyphens, starting with a
/// letter. Names are used as file names, so they are kept simple.
pub fn check_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "`{name}` is not a valid app name: use 1 to 64 lowercase letters, digits and hyphens, starting with a letter"
        ))
    }
}

/// Checks the entry path: a relative path to a `.wasm` file that stays inside the app.
fn check_entry(path: &str) -> Result<(), String> {
    let leaves_the_app = path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if leaves_the_app {
        return Err(format!(
            "`{path}` must be a path inside the app, with `/` between folders and no `.` or `..`"
        ));
    }
    if !path.ends_with(".wasm") {
        return Err(format!("`{path}` must be a .wasm file"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
manifest_version = 1

[app]
name = "hello-world"
version = "0.1.0"

[execution]
entry = "hello.wasm"
"#;

    #[test]
    fn reads_a_manifest_and_fills_in_defaults() {
        let manifest: Manifest = MINIMAL.parse().unwrap();
        assert_eq!(manifest.name, "hello-world");
        assert_eq!(manifest.version, semver::Version::new(0, 1, 0));
        assert_eq!(manifest.entry, "hello.wasm");
        assert_eq!(manifest.limits, Limits::default());
        assert!(manifest.capabilities.is_empty());

        let with_storage: Manifest = format!("{MINIMAL}\n[capabilities]\nstorage = true\n")
            .parse()
            .unwrap();
        assert!(with_storage.capabilities.contains(&Capability::Storage));
    }

    #[test]
    fn unknown_keys_are_errors() {
        let typo = MINIMAL.replace("[execution]", "[limits]\nmemroy_mb = 8\n\n[execution]");
        let err = typo.parse::<Manifest>().unwrap_err();
        assert!(err.to_string().contains("memroy_mb"), "{err}");
    }

    #[test]
    fn bad_values_are_refused() {
        let cases = [
            ("manifest_version = 1", "", "manifest_version"),
            ("hello-world", "Hello World", "app.name"),
            ("0.1.0", "v1", "app.version"),
            ("hello.wasm", "../hello.wasm", "execution.entry"),
            ("hello.wasm", "hello.wat", "execution.entry"),
            (
                "[execution]",
                "[limits]\nmemory_mb = 0\n[execution]",
                "limits.memory_mb",
            ),
        ];
        for (from, to, field) in cases {
            match MINIMAL.replace(from, to).parse::<Manifest>() {
                Err(ManifestError::Invalid { field: got, .. }) => assert_eq!(got, field),
                other => panic!("{to}: expected a problem with {field}, got {other:?}"),
            }
        }
    }
}
