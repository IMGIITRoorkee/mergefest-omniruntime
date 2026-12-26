//! The whole path: bundle, check, load, run.

use std::collections::BTreeSet;

use omnirt_bundle::{Bundle, BundleError};
use omnirt_host::{HostError, Storage};
use omnirt_manifest::Capability;
use omnirt_runtime::{LoadError, RunError};

use crate::support::{Logs, bundle, bundle_of, load, storage, wasm};

#[test]
fn hello_world_runs_from_bundle_bytes() {
    let bytes = bundle("hello", "").to_bytes();
    let app = load(&Bundle::read(bytes.as_slice()).unwrap()).unwrap();
    let logs = Logs::default();

    let report = app
        .run(logs.options(BTreeSet::new(), &Storage::new()))
        .unwrap();

    assert_eq!(logs.lines(), ["Hello from OmniRuntime!"]);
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
    let err = load(&bundle("counter", "")).err().unwrap();
    assert!(
        matches!(
            err,
            LoadError::MissingCapability {
                capability: Capability::Storage,
                ..
            }
        ),
        "{err}"
    );

    let asks = load(&bundle("counter", "[capabilities]\nstorage = true\n")).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());

    let err = asks.run(logs.options(BTreeSet::new(), &data)).unwrap_err();
    assert!(
        matches!(&err, RunError::CapabilityDenied(d) if d.capability == Capability::Storage),
        "{err:?}"
    );
    assert!(logs.lines().is_empty());
}

const STORAGE: &str = "[capabilities]\nstorage = true\n";

#[test]
fn storage_delete_removes_only_the_callers_key_and_reports_missing_on_repeat() {
    let counter = load(&bundle("counter", STORAGE)).unwrap();
    let delete = load(&bundle_of("counter", wasm("storage-delete"), STORAGE)).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());
    let own = data.for_app("counter", 1024).unwrap();
    own.set(b"keep", b"kept").unwrap();
    let other = data.for_app("another_app", 1024).unwrap();
    other.set(b"count", b"7").unwrap();

    counter.run(logs.options(storage(), &data)).unwrap();
    delete.run(logs.options(storage(), &data)).unwrap();
    delete.run(logs.options(storage(), &data)).unwrap();
    counter.run(logs.options(storage(), &data)).unwrap();

    assert_eq!(logs.lines(), ["count: 1", "deleted", "missing", "count: 1"]);
    assert_eq!(own.get(b"keep"), Some(b"kept".to_vec()));
    assert_eq!(other.get(b"count"), Some(b"7".to_vec()));
}

#[test]
fn denied_storage_delete_leaves_existing_data_intact() {
    // The two modules use the same app name so they share the same keys.
    let counter = load(&bundle("counter", STORAGE)).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());
    counter.run(logs.options(storage(), &data)).unwrap();

    let missing = load(&bundle_of("counter", wasm("storage-delete"), ""))
        .err()
        .unwrap();
    assert!(
        matches!(
            missing,
            LoadError::MissingCapability {
                name: "storage_delete",
                capability: Capability::Storage
            }
        ),
        "{missing:?}"
    );

    let delete = load(&bundle_of("counter", wasm("storage-delete"), STORAGE)).unwrap();
    let err = delete
        .run(logs.options(BTreeSet::new(), &data))
        .unwrap_err();
    assert!(
        matches!(err, RunError::CapabilityDenied(ref denied)
        if denied.capability == Capability::Storage && denied.function == "omnirt.storage_delete"),
        "{err:?}"
    );

    counter.run(logs.options(storage(), &data)).unwrap();
    assert_eq!(logs.lines(), ["count: 1", "count: 2"]);
}

#[test]
fn storage_delete_checks_permission_before_reading_the_key() {
    let function = omnirt_host::function("storage_delete").unwrap();
    assert_eq!(function.capability, Some(Capability::Storage));
    let module = wat::parse_str(
        r#"(module
        (import "omnirt" "storage_delete" (func $delete (param i32 i32) (result i32)))
        (memory (export "memory") 1)
        (func (export "run") (drop (call $delete (i32.const 65536) (i32.const 1)))))"#,
    )
    .unwrap();
    let app = load(&bundle_of("bad_pointer", module, STORAGE)).unwrap();
    let (logs, data) = (Logs::default(), Storage::new());
    let denied = app.run(logs.options(BTreeSet::new(), &data)).unwrap_err();
    assert!(matches!(denied, RunError::CapabilityDenied(_)));
    let granted = app.run(logs.options(storage(), &data)).unwrap_err();
    assert!(matches!(
        granted,
        RunError::Host(HostError::OutOfBounds { .. })
    ));
}

#[test]
fn a_crash_is_reported() {
    let app = load(&bundle("crash", "")).unwrap();
    let err = app.run(Logs::default().options(BTreeSet::new(), &Storage::new()));
    assert!(matches!(err, Err(RunError::Crashed(_))), "{err:?}");
}
