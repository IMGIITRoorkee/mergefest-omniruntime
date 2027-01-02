//! What host functions cost in fuel.

use std::collections::BTreeSet;

use omnirt_host::fuel::{CALL, COPIED_BYTE, SAVED_BYTE, STORAGE_CHANGE};
use omnirt_host::{ExecutionContext, Person, Storage};
use omnirt_manifest::Capability;
use omnirt_runtime::{LimitExceeded, RunError, RunOptions, RunReport};

use crate::support::{Logs, bundle, bundle_of, load, storage, wasm};

const CAPABILITIES: &str =
    "[capabilities]\nstorage = true\nclock = true\ndata_points = [\"person.full_name\"]\n";

/// Runs `body` in a module that imports every host function. Its memory starts with the
/// key `k`, and has `person.full_name` at 16. The run has an input of 300 bytes.
fn run(body: &str, limits: &str, storage: &Storage) -> Result<RunReport, RunError> {
    let wat = format!(
        r#"(module
            (import "omnirt" "log" (func $log (param i32 i32)))
            (import "omnirt" "storage_get" (func $get (param i32 i32 i32 i32) (result i32)))
            (import "omnirt" "storage_set" (func $set (param i32 i32 i32 i32) (result i32)))
            (import "omnirt" "storage_delete" (func $delete (param i32 i32) (result i32)))
            (import "omnirt" "data_point_get" (func $point (param i32 i32 i32 i32) (result i32)))
            (import "omnirt" "clock_now" (func $now (result i32)))
            (import "omnirt" "input_get" (func $input (param i32 i32) (result i32)))
            (import "omnirt" "output_set" (func $output (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "k")
            (data (i32.const 16) "person.full_name")
            (func (export "run") {body}))"#
    );
    let extra = format!("{CAPABILITIES}[limits]\n{limits}\n");
    let app = load(&bundle_of("costs", wat::parse_str(wat).unwrap(), &extra)).unwrap();
    let context = ExecutionContext::for_person(Person {
        full_name: "Asha Rao".to_owned(),
        enrolment_number: None,
        roles: Vec::new(),
    });
    let allowed = BTreeSet::from([
        Capability::Storage,
        Capability::Clock,
        Capability::PersonFullName,
    ]);
    app.run(RunOptions {
        input: Some(vec![7; 300]),
        ..Logs::default().options_with(allowed, storage, context)
    })
}

#[test]
fn each_call_costs_what_the_docs_say() {
    const SET: &str =
        "(drop (call $set (i32.const 0) (i32.const 1) (i32.const 64) (i32.const 1000)))";
    let dir = tempfile::tempdir().unwrap();
    for storage in [Storage::new(), Storage::on_disk(dir.path())] {
        let costs = |body: &str, cost: u64| {
            // Starting the app uses fuel too, so leave out what an empty run uses.
            let empty = run("", "", &storage).unwrap().fuel_used;
            let used = run(body, "", &storage).unwrap().fuel_used - empty;
            // The app's own instructions use a little as well.
            assert!(
                (cost..cost + 50).contains(&used),
                "{body}: {used}, not {cost}"
            );
        };
        costs(
            "(call $log (i32.const 64) (i32.const 500))",
            CALL + 500 * COPIED_BYTE,
        );
        costs("(drop (call $now))", CALL);
        costs(
            "(drop (call $point (i32.const 16) (i32.const 16) (i32.const 64) (i32.const 100)))",
            CALL + (16 + 8) * COPIED_BYTE,
        );
        costs(
            "(drop (call $input (i32.const 64) (i32.const 300)))",
            CALL + 300 * COPIED_BYTE,
        );
        // Nothing is copied when the input doesn't fit, or the output is over the limit.
        costs("(drop (call $input (i32.const 64) (i32.const 299)))", CALL);
        costs(
            "(drop (call $output (i32.const 64) (i32.const 400)))",
            CALL + 400 * COPIED_BYTE,
        );
        costs("(drop (call $output (i32.const 0) (i32.const -1)))", CALL);
        // The first write finds nothing stored, the second 1001 bytes.
        let set = CALL + 1001 * COPIED_BYTE + STORAGE_CHANGE;
        costs(SET, set);
        costs(SET, set + 1001 * SAVED_BYTE);
        // A value costs the same when the buffer is too small for it.
        for buffer in [2000, 0] {
            costs(
                &format!(
                    "(drop (call $get (i32.const 0) (i32.const 1) (i32.const 64) (i32.const {buffer})))"
                ),
                CALL + 1001 * COPIED_BYTE,
            );
        }
        costs(
            "(drop (call $delete (i32.const 0) (i32.const 1)))",
            CALL + COPIED_BYTE + STORAGE_CHANGE + 1001 * SAVED_BYTE,
        );
    }
}

#[test]
fn a_component_pays_for_its_input_and_output() {
    let app = load(&bundle("component-io", "")).unwrap();
    let used = |len: usize| {
        let report = app.run(RunOptions {
            input: Some(vec![7; len]),
            ..RunOptions::default()
        });
        report.unwrap().fuel_used
    };
    // The same bytes come in and go out. The app's own instructions use some fuel as well.
    let more = used(100_000) - used(0);
    let cost = 2 * 100_000 * COPIED_BYTE;
    assert!((cost..cost + 50_000).contains(&more), "{more}, not {cost}");
}

#[test]
fn a_storage_loop_stops_on_fuel_before_the_time_limit() {
    // With the default limits, for both kinds of app.
    for fixture in ["storage-loop", "component-storage-loop"] {
        let extra = "[capabilities]\nstorage = true\n";
        let app = load(&bundle_of("looping", wasm(fixture), extra)).unwrap();
        let err = app
            .run(Logs::default().options(storage(), &Storage::new()))
            .unwrap_err();
        assert!(
            matches!(err, RunError::Limit(LimitExceeded::Fuel { limit }) if limit == app.limits().fuel),
            "{fixture}: {err}"
        );
    }
}

#[test]
fn a_call_the_app_cannot_pay_for_does_nothing() {
    let storage = Storage::new();
    let err = run(
        "(drop (call $set (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 1)))",
        &format!("fuel = {STORAGE_CHANGE}"),
        &storage,
    )
    .unwrap_err();
    assert!(
        matches!(err, RunError::Limit(LimitExceeded::Fuel { .. })),
        "{err}"
    );
    assert_eq!(storage.for_app("costs", 1024).unwrap().get(b"k"), None);
}
