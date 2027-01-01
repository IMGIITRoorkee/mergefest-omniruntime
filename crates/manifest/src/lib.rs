//! Reads and checks `app.toml`, the file that describes an app.
//!
//! ```toml
//! manifest_version = 1
//!
//! [app]
//! name = "hello_world"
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
//! clock = false
//! data_points = ["person.full_name"]
//! ```
//!
//! Unknown keys are errors, so a typo such as `memroy_mb` is reported instead of being
//! ignored. The full format is in `docs/application-format.md`.

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::Deserialize;

pub mod origin;
pub use origin::Origin;

/// The only `manifest_version` this crate understands.
pub const MANIFEST_VERSION: u32 = 1;

/// The largest `limits.memory_mb`. A wasm32 memory can't grow past 4 GiB.
pub const MAX_MEMORY_MB: u32 = 4096;
/// The largest `limits.timeout_ms`: ten minutes.
pub const MAX_TIMEOUT_MS: u64 = 600_000;
/// The largest `limits.storage_kb`: 16 MiB. Storage is kept in the host's memory, and on
/// disk every write saves all of it again.
pub const MAX_STORAGE_KB: u32 = 16_384;

/// Something an app can ask to be allowed to do, beyond computing and logging.
///
/// Asking is not the same as being allowed: the host decides what to grant when it runs
/// the app. See `docs/capability-system.md`.
///
/// Some capabilities are *data points*: one piece of information about the person using
/// the app, named exactly as Omniport names it, such as `person.full_name`. An app asks
/// for them in `data_points = [...]` under `[capabilities]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// Read and write the app's own key-value storage.
    Storage,
    /// Read the current date and time.
    Clock,
    /// Read the full name of the person using the app (data point `person.full_name`).
    PersonFullName,
    /// Make outbound HTTP requests to allowed origins.
    Network,
}

impl Capability {
    /// Every capability.
    pub const ALL: &'static [Capability] = &[
        Capability::Storage,
        Capability::Clock,
        Capability::PersonFullName,
        Capability::Network,
    ];

    /// The name used in `app.toml`, on the command line and in messages. For a data point,
    /// it is Omniport's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Capability::Storage => "storage",
            Capability::Clock => "clock",
            Capability::PersonFullName => "person.full_name",
            Capability::Network => "network",
        }
    }

    /// Whether this capability is a data point about the person using the app.
    pub fn is_data_point(self) -> bool {
        match self {
            Capability::Storage | Capability::Clock | Capability::Network => false,
            Capability::PersonFullName => true,
        }
    }

    /// The data point called `name`, if omnirt supports it.
    pub fn data_point(name: &str) -> Option<Capability> {
        Capability::ALL
            .iter()
            .copied()
            .find(|c| c.is_data_point() && c.name() == name)
    }

    /// The names of every data point omnirt supports, for messages.
    pub fn data_point_names() -> String {
        let names: Vec<_> = Capability::ALL
            .iter()
            .filter(|c| c.is_data_point())
            .map(|c| c.name())
            .collect();
        names.join(", ")
    }

    /// What to write under `[capabilities]` in `app.toml` to ask for this capability.
    pub fn how_to_ask(self) -> String {
        if self.is_data_point() {
            format!("data_points = [\"{self}\"]")
        } else if self == Capability::Network {
            "network = [\"https://api.example.com\"]".to_owned()
        } else {
            format!("{self} = true")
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
    /// The app's name. It is also the name of its storage, and matches Omniport's
    /// `nomenclature.name` rules.
    pub name: String,
    /// The app's version.
    pub version: semver::Version,
    /// A one-line description, if given.
    pub description: Option<String>,
    /// Path of the app's WebAssembly module, relative to `app.toml`.
    pub entry: String,
    /// The optional `[build]` table.
    pub build: Option<Build>,
    /// The `[limits]` table, with defaults filled in.
    pub limits: Limits,
    /// What the app asks to be allowed to do.
    pub capabilities: BTreeSet<Capability>,
    /// Origins the app asks to make HTTP requests to (`capabilities.network`).
    pub network_origins: BTreeSet<Origin>,
}

/// The optional `[build]` table.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    /// The program and its arguments to run before bundling, e.g.
    /// `["cargo", "build", "--target", "wasm32-unknown-unknown", "--release"]`.
    pub command: Vec<String>,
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
    /// The most the app may store, in KiB of keys and values together.
    pub storage_kb: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_mb: 64,
            timeout_ms: 3_000,
            fuel: 1_000_000_000,
            storage_kb: 1_024,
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
    /// The bytes supplied to [`Manifest::from_slice`] are not UTF-8.
    #[error("app.toml is not valid UTF-8 text")]
    Utf8(#[from] std::str::Utf8Error),
    /// The problems found while checking the decoded manifest.
    #[error("{}", DisplayProblems(.0))]
    Invalid(Vec<Problem>),
}

/// One problem with a manifest value.
#[derive(Debug, PartialEq, Eq)]
pub struct Problem {
    /// The field, e.g. `app.name`.
    pub field: &'static str,
    /// What is wrong and how to fix it.
    pub message: String,
}

impl Problem {
    fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

struct DisplayProblems<'a>(&'a [Problem]);

impl fmt::Display for DisplayProblems<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.0.len();
        let label = if count == 1 { "problem" } else { "problems" };
        write!(f, "app.toml has {count} {label}:")?;
        for Problem { field, message } in self.0 {
            write!(f, "\n  - `{field}`: {message}")?;
        }
        Ok(())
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
        std::str::from_utf8(bytes)?.parse()
    }
}

/// `app.toml` exactly as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    manifest_version: Option<u32>,
    app: RawApp,
    execution: RawExecution,
    build: Option<Build>,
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
    #[serde(default)]
    clock: bool,
    #[serde(default)]
    data_points: Vec<String>,
    #[serde(default)]
    network: Vec<String>,
}

impl FromStr for Manifest {
    type Err = ManifestError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let raw: RawManifest = toml::from_str(text)?;
        let mut problems = Vec::new();

        match raw.manifest_version {
            Some(MANIFEST_VERSION) => {}
            Some(other) => problems.push(Problem::new(
                "manifest_version",
                format!("is {other}, but this omnirt only understands {MANIFEST_VERSION}"),
            )),
            None => problems.push(Problem::new(
                "manifest_version",
                format!("is missing: add `manifest_version = {MANIFEST_VERSION}` at the top"),
            )),
        }

        if let Err(message) = check_name(&raw.app.name) {
            problems.push(Problem::new("app.name", message));
        }
        let version = semver::Version::parse(&raw.app.version);
        if let Err(err) = &version {
            problems.push(Problem::new(
                "app.version",
                format!("`{}` is not a version like `0.1.0`: {err}", raw.app.version),
            ));
        }
        if let Err(message) = check_entry(&raw.execution.entry) {
            problems.push(Problem::new("execution.entry", message));
        }

        if let Some(build) = &raw.build {
            if build.command.is_empty() {
                problems.push(Problem::new(
                    "build.command",
                    "must not be empty: give the program and its arguments, such as `[\"cargo\", \"build\", \"--target\", \"wasm32-unknown-unknown\", \"--release\"]`",
                ));
            } else if build.command[0].trim().is_empty() {
                problems.push(Problem::new(
                    "build.command",
                    "the program name (first item) must not be empty",
                ));
            }
        }

        let limits = raw.limits;
        if limits.memory_mb == 0 || limits.memory_mb > MAX_MEMORY_MB {
            problems.push(Problem::new(
                "limits.memory_mb",
                format!("must be from 1 to {MAX_MEMORY_MB}"),
            ));
        }
        if limits.timeout_ms == 0 || limits.timeout_ms > MAX_TIMEOUT_MS {
            problems.push(Problem::new(
                "limits.timeout_ms",
                format!("must be from 1 to {MAX_TIMEOUT_MS}"),
            ));
        }
        if limits.fuel == 0 {
            problems.push(Problem::new("limits.fuel", "must be at least 1"));
        }
        if limits.storage_kb == 0 || limits.storage_kb > MAX_STORAGE_KB {
            problems.push(Problem::new(
                "limits.storage_kb",
                format!("must be from 1 to {MAX_STORAGE_KB}"),
            ));
        }

        let mut capabilities = BTreeSet::new();
        if raw.capabilities.storage {
            capabilities.insert(Capability::Storage);
        }
        if raw.capabilities.clock {
            capabilities.insert(Capability::Clock);
        }
        for name in &raw.capabilities.data_points {
            if let Some(data_point) = Capability::data_point(name) {
                capabilities.insert(data_point);
            } else {
                problems.push(Problem::new(
                    "capabilities.data_points",
                    format!(
                        "has `{name}`, which is not a data point omnirt supports (supported: {})",
                        Capability::data_point_names()
                    ),
                ));
            }
        }

        let mut network_origins = BTreeSet::new();
        for entry in &raw.capabilities.network {
            match Origin::parse(entry) {
                Ok(origin) => {
                    network_origins.insert(origin);
                }
                Err(message) => {
                    problems.push(Problem::new("capabilities.network", message));
                }
            }
        }
        if !network_origins.is_empty() {
            capabilities.insert(Capability::Network);
        }

        match version {
            Ok(version) if problems.is_empty() => Ok(Manifest {
                name: raw.app.name,
                version,
                description: raw.app.description,
                entry: raw.execution.entry,
                build: raw.build,
                limits,
                capabilities,
                network_origins,
            }),
            _ => Err(ManifestError::Invalid(problems)),
        }
    }
}

/// Checks an app name: 1 to 64 lowercase letters, digits and underscores, starting with a
/// letter, such as `mess_menu`. These are the names Omniport gives its apps
/// (`nomenclature.name`), which it also uses as Python module names, so hyphens aren't
/// allowed. Names are also used as file names, so they are kept simple.
pub fn check_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "`{name}` is not a valid app name: use 1 to 64 lowercase letters, digits and underscores, starting with a letter, such as `mess_menu`"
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
name = "hello_world"
version = "0.1.0"

[execution]
entry = "hello.wasm"
"#;

    #[test]
    fn an_app_asks_for_the_clock_by_name() {
        let with = |value| format!("{MINIMAL}\n[capabilities]\nclock = {value}\n").parse();
        let asks: Manifest = with(true).unwrap();
        assert_eq!(asks.capabilities, BTreeSet::from([Capability::Clock]));
        let doesnt: Manifest = with(false).unwrap();
        assert!(doesnt.capabilities.is_empty());
        assert_eq!("clock".parse(), Ok(Capability::Clock));
    }

    #[test]
    fn reads_a_manifest_and_fills_in_defaults() {
        let manifest: Manifest = MINIMAL.parse().unwrap();
        assert_eq!(manifest.name, "hello_world");
        assert_eq!(manifest.version, semver::Version::new(0, 1, 0));
        assert_eq!(manifest.entry, "hello.wasm");
        assert_eq!(manifest.build, None);
        assert_eq!(manifest.limits, Limits::default());
        assert!(manifest.capabilities.is_empty());

        let with_storage: Manifest = format!("{MINIMAL}\n[capabilities]\nstorage = true\n")
            .parse()
            .unwrap();
        assert!(with_storage.capabilities.contains(&Capability::Storage));
    }

    #[test]
    fn data_points_are_asked_for_by_their_omniport_names() {
        let manifest: Manifest =
            format!("{MINIMAL}\n[capabilities]\ndata_points = [\"person.full_name\"]\n")
                .parse()
                .unwrap();
        assert_eq!(
            manifest.capabilities,
            BTreeSet::from([Capability::PersonFullName])
        );
        assert_eq!(
            "person.full_name".parse::<Capability>(),
            Ok(Capability::PersonFullName)
        );
    }

    #[test]
    fn unsupported_data_points_are_refused() {
        // `person.email` is an Omniport data point omnirt doesn't support yet, `storage`
        // isn't a data point, and `full_name` isn't Omniport's name for one.
        for name in ["person.email", "storage", "full_name"] {
            let text = format!("{MINIMAL}\n[capabilities]\ndata_points = [\"{name}\"]\n");
            match text.parse::<Manifest>() {
                Err(ManifestError::Invalid(problems)) => {
                    let [problem] = problems.as_slice() else {
                        panic!("expected one problem, got {problems:?}");
                    };
                    assert_eq!(problem.field, "capabilities.data_points");
                    assert!(problem.message.contains(name), "{}", problem.message);
                }
                other => panic!("{name}: expected it to be refused, got {other:?}"),
            }
        }
    }

    #[test]
    fn app_names_follow_omniports_rules() {
        for good in ["mess_menu", "a", "app2", "people_search"] {
            assert_eq!(check_name(good), Ok(()), "{good}");
        }
        for bad in ["mess-menu", "Mess_menu", "_menu", "2app", "", "mess menu"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn unknown_keys_are_errors() {
        let typo = MINIMAL.replace("[execution]", "[limits]\nmemroy_mb = 8\n\n[execution]");
        let err = typo.parse::<Manifest>().unwrap_err();
        assert!(matches!(err, ManifestError::Syntax(_)), "{err}");
        assert!(err.to_string().contains("memroy_mb"), "{err}");
    }

    #[test]
    fn invalid_input_stops_before_value_checks() {
        for text in [
            MINIMAL.replace("\"hello_world\"", "\"unterminated"),
            MINIMAL.replace("\"hello_world\"", "false"),
            MINIMAL.replace("name = \"hello_world\"", ""),
        ] {
            assert!(matches!(
                text.parse::<Manifest>(),
                Err(ManifestError::Syntax(_))
            ));
        }
        assert!(matches!(
            Manifest::from_slice(&[0xff]),
            Err(ManifestError::Utf8(_))
        ));
    }

    #[test]
    fn bad_values_are_refused() {
        let cases = [
            ("manifest_version = 1", "", "manifest_version"),
            ("hello_world", "Hello World", "app.name"),
            ("hello_world", "hello-world", "app.name"),
            ("0.1.0", "v1", "app.version"),
            ("hello.wasm", "../hello.wasm", "execution.entry"),
            ("hello.wasm", "hello.wat", "execution.entry"),
            (
                "[execution]",
                "[limits]\nmemory_mb = 0\n[execution]",
                "limits.memory_mb",
            ),
            (
                "[execution]",
                "[limits]\nstorage_kb = 0\n[execution]",
                "limits.storage_kb",
            ),
            (
                "[execution]",
                "[limits]\nstorage_kb = 16385\n[execution]",
                "limits.storage_kb",
            ),
        ];
        for (from, to, field) in cases {
            match MINIMAL.replace(from, to).parse::<Manifest>() {
                Err(ManifestError::Invalid(problems)) => {
                    let [problem] = problems.as_slice() else {
                        panic!("expected one problem, got {problems:?}");
                    };
                    assert_eq!(problem.field, field);
                }
                other => panic!("{to}: expected a problem with {field}, got {other:?}"),
            }
        }
    }

    #[test]
    fn reports_problems_across_fields_and_data_points() {
        let text = r#"
manifest_version = 2

[app]
name = "Hello World"
version = "v1"

[execution]
entry = "../app.wasm"

[limits]
memory_mb = 0
timeout_ms = 600001
fuel = 0

[capabilities]
data_points = ["person.email", "person.full_name", "person.phone"]
"#;
        let err = Manifest::from_slice(text.as_bytes()).unwrap_err();
        let ManifestError::Invalid(problems) = &err else {
            panic!("expected value problems, got {err:?}");
        };
        let fields: Vec<_> = problems.iter().map(|problem| problem.field).collect();
        assert_eq!(
            fields,
            [
                "manifest_version",
                "app.name",
                "app.version",
                "execution.entry",
                "limits.memory_mb",
                "limits.timeout_ms",
                "limits.fuel",
                "capabilities.data_points",
                "capabilities.data_points",
            ]
        );
        assert!(problems[7].message.contains("person.email"));
        assert!(problems[8].message.contains("person.phone"));

        let output = err.to_string();
        let mut lines = output.lines();
        assert_eq!(lines.next(), Some("app.toml has 9 problems:"));
        for Problem { field, message } in problems {
            assert_eq!(
                lines.next(),
                Some(format!("  - `{field}`: {message}").as_str())
            );
        }
        assert_eq!(lines.next(), None);
    }

    #[test]
    fn build_section_is_optional_and_validated() {
        let with_build: Manifest =
            format!("{MINIMAL}\n[build]\ncommand = [\"cargo\", \"build\", \"--release\"]\n")
                .parse()
                .unwrap();
        assert_eq!(
            with_build.build,
            Some(Build {
                command: vec!["cargo".into(), "build".into(), "--release".into()],
            })
        );

        for bad in ["command = []", "command = [\"\"]", "command = [\"   \"]"] {
            let text = format!("{MINIMAL}\n[build]\n{bad}\n");
            match text.parse::<Manifest>() {
                Err(ManifestError::Invalid(problems)) => {
                    assert_eq!(problems.len(), 1, "{bad}: {problems:?}");
                    assert_eq!(problems[0].field, "build.command");
                }
                other => panic!("{bad}: expected build.command error, got {other:?}"),
            }
        }
    }

    #[test]
    fn network_origins_are_parsed_normalized_and_validated() {
        let text = format!(
            "{MINIMAL}\n[capabilities]\nnetwork = [\"HTTPS://API.Example.COM:443\", \"https://other.example.com:8443\"]\n"
        );
        let manifest: Manifest = text.parse().unwrap();
        assert!(manifest.capabilities.contains(&Capability::Network));
        assert_eq!(
            manifest.network_origins,
            BTreeSet::from([
                "https://api.example.com".parse().unwrap(),
                "https://other.example.com:8443".parse().unwrap(),
            ])
        );
        assert_eq!("network".parse(), Ok(Capability::Network));

        let empty: Manifest = format!("{MINIMAL}\n[capabilities]\nnetwork = []\n")
            .parse()
            .unwrap();
        assert!(!empty.capabilities.contains(&Capability::Network));
        assert!(empty.network_origins.is_empty());

        let bad = format!("{MINIMAL}\n[capabilities]\nnetwork = [\"https://example.com/path\"]\n");
        match bad.parse::<Manifest>() {
            Err(ManifestError::Invalid(problems)) => {
                assert_eq!(problems.len(), 1);
                assert_eq!(problems[0].field, "capabilities.network");
            }
            other => panic!("expected capabilities.network error, got {other:?}"),
        }
    }
}
