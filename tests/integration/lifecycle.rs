//! The whole path: bundle, check, load, run.

use std::collections::BTreeSet;

use openrt_bundle::{Bundle, BundleError};
use openrt_host::Storage;
use openrt_manifest::Capability;
use openrt_runtime::RunError;

use crate::support::{Logs, bundle, load, storage};

#[test]
fn hello_world_runs_from_bundle_bytes() {
    let bytes = bundle("hello", "").to_bytes();
    let app = load(&Bundle::read(bytes.as_slice()).unwrap()).unwrap();
    let logs = Logs::default();

    let report = app
        .run(logs.options(BTreeSet::new(), &Storage::new()))
        .unwrap();

    assert_eq!(logs.lines(), ["Hello from OpenRuntime!"]);
    assert!(report.fuel_used > 0);
}

#[test]
fn a_changed_bundle_is_refused_before_anything_runs() {
    let mut bytes = bundle("hello", "").to_bytes();
    let at = bytes.windows(5).position(|w| w == b"Hello").unwrap();
    bytes[at] = b'J';
    assert!(matches!(
        Bundle::read(bytes.as_slice()),
        Err(BundleError::HashMismatch(path)) if path == "app.wasm"
    ));
}

#[test]
fn storage_works_when_asked_for_and_granted() {
    let app = load(&bundle("counter", "[capabilities]\nstorage = true\n")).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());
    for _ in 0..3 {
        app.run(logs.options(storage(), &data)).unwrap();
    }
    assert_eq!(logs.lines(), ["count: 1", "count: 2", "count: 3"]);
}

#[test]
fn storage_needs_both_the_manifest_and_the_host_to_allow_it() {
    let asks = load(&bundle("counter", "[capabilities]\nstorage = true\n")).unwrap();
    let does_not_ask = load(&bundle("counter", "")).unwrap();
    let logs = Logs::default();

    // The app asks, but the host doesn't allow it; then the host allows it, but the app
    // never asked. Either way the call is refused before it does anything.
    for (app, allowed) in [(&asks, BTreeSet::new()), (&does_not_ask, storage())] {
        match app.run(logs.options(allowed, &Storage::new())) {
            Err(RunError::CapabilityDenied(denied)) => {
                assert_eq!(denied.capability, Capability::Storage);
            }
            other => panic!("expected the storage call to be refused, got {other:?}"),
        }
    }
    assert!(logs.lines().is_empty());
}

#[test]
fn a_crash_is_reported() {
    let app = load(&bundle("crash", "")).unwrap();
    let err = app.run(Logs::default().options(BTreeSet::new(), &Storage::new()));
    assert!(matches!(err, Err(RunError::Crashed(_))), "{err:?}");
}
