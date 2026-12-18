//! Runs and apps can't see each other.

use std::collections::BTreeSet;

use openrt_host::Storage;

use crate::support::{Logs, bundle, bundle_of, load, storage, wasm};

#[test]
fn every_run_starts_with_fresh_memory() {
    // The app adds one to a number in its memory. If runs shared memory, it would count up.
    let app = load(&bundle("memory-counter", "")).unwrap();
    let logs = Logs::default();
    for _ in 0..3 {
        app.run(logs.options(BTreeSet::new(), &Storage::new()))
            .unwrap();
    }
    assert_eq!(logs.lines(), ["runs: 1", "runs: 1", "runs: 1"]);
}

#[test]
fn apps_have_separate_storage() {
    let extra = "[capabilities]\nstorage = true\n";
    let first = load(&bundle_of("first-app", wasm("counter"), extra)).unwrap();
    let second = load(&bundle_of("second-app", wasm("counter"), extra)).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());

    first.run(logs.options(storage(), &data)).unwrap();
    first.run(logs.options(storage(), &data)).unwrap();
    second.run(logs.options(storage(), &data)).unwrap();

    // Both use the key "count", but the second app starts from zero.
    assert_eq!(logs.lines(), ["count: 1", "count: 2", "count: 1"]);
}
