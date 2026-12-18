//! Helpers shared by the tests.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use openrt_bundle::Bundle;
use openrt_host::Storage;
use openrt_manifest::Capability;
use openrt_runtime::{App, LoadError, RunOptions, Runtime};

/// The binary module for `tests/fixtures/<name>.wat`.
pub fn wasm(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../../tests/fixtures/{name}.wat",
        env!("CARGO_MANIFEST_DIR")
    );
    wat::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A bundle of app `name`, whose module is `wasm`, with `extra` added to its `app.toml`.
pub fn bundle_of(name: &str, wasm: Vec<u8>, extra: &str) -> Bundle {
    let manifest = format!(
        "manifest_version = 1\n[app]\nname = \"{name}\"\nversion = \"0.1.0\"\n\
         [execution]\nentry = \"app.wasm\"\n{extra}"
    );
    Bundle::from_files(BTreeMap::from([
        ("app.toml".to_owned(), manifest.into_bytes()),
        ("app.wasm".to_owned(), wasm),
    ]))
    .unwrap()
}

/// A bundle of the fixture `fixture`, named after it.
pub fn bundle(fixture: &str, extra: &str) -> Bundle {
    bundle_of(fixture, wasm(fixture), extra)
}

/// Loads a bundle.
pub fn load(bundle: &Bundle) -> Result<App, LoadError> {
    Runtime::new().unwrap().load(bundle)
}

/// The set holding just the storage capability.
pub fn storage() -> BTreeSet<Capability> {
    BTreeSet::from([Capability::Storage])
}

/// Collects the lines apps log.
#[derive(Clone, Default)]
pub struct Logs(Arc<Mutex<Vec<String>>>);

impl Logs {
    /// Options that allow `allowed`, use `storage`, and log into these logs.
    pub fn options(&self, allowed: BTreeSet<Capability>, storage: &Storage) -> RunOptions {
        let lines = self.0.clone();
        RunOptions {
            allowed,
            storage: storage.clone(),
            log: Arc::new(move |line: &str| lines.lock().unwrap().push(line.to_owned())),
        }
    }

    /// Every line so far.
    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}
