//! Input and output: a run is given some bytes, and hands some back.

use std::collections::BTreeSet;

use omnirt_host::{HostError, MAX_INPUT_BYTES, MAX_OUTPUT_BYTES, Storage};
use omnirt_runtime::{RunError, RunOptions, RunReport};

use crate::support::{Logs, bundle, bundle_of, load};

/// Runs `fixture` with `input`. Gives the report and what the app logged.
fn run(fixture: &str, input: Option<&[u8]>) -> (Result<RunReport, RunError>, Vec<String>) {
    let logs = Logs::default();
    let report = load(&bundle(fixture, "")).unwrap().run(RunOptions {
        input: input.map(<[u8]>::to_vec),
        ..logs.options(BTreeSet::new(), &Storage::new())
    });
    (report, logs.lines())
}

/// Runs an app written as `body`, the instructions of its `run` function, with "hello" as
/// its input.
fn run_body(body: &str) -> Result<RunReport, RunError> {
    let text = format!(
        r#"(module
            (import "omnirt" "input_get" (func $input (param i32 i32) (result i32)))
            (import "omnirt" "output_set" (func $output (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (func (export "run") {body}))"#
    );
    let app = load(&bundle_of("inline", wat::parse_str(text).unwrap(), "")).unwrap();
    app.run(RunOptions {
        input: Some(b"hello".to_vec()),
        ..RunOptions::default()
    })
}

#[test]
fn an_app_changes_its_input_into_its_output() {
    let (report, logs) = run("uppercase", Some(b"rajma chawal, 7:30 pm"));
    assert_eq!(
        report.unwrap().output.as_deref(),
        Some(&b"RAJMA CHAWAL, 7:30 PM"[..])
    );
    assert!(logs.is_empty());
}

#[test]
fn an_empty_input_is_not_the_same_as_no_input() {
    let (report, logs) = run("uppercase", Some(b""));
    assert_eq!(report.unwrap().output, Some(vec![]));
    assert!(logs.is_empty());

    let (report, logs) = run("uppercase", None);
    assert_eq!(report.unwrap().output, None);
    assert_eq!(logs, ["no input"]);
}

#[test]
fn an_app_that_uses_neither_runs_as_before() {
    for input in [None, Some(&b"ignored"[..])] {
        let (report, logs) = run("hello", input);
        assert_eq!(report.unwrap().output, None);
        assert_eq!(logs, ["Hello from OmniRuntime!"]);
    }
}

#[test]
fn the_input_can_be_any_bytes_up_to_the_limit() {
    let most = vec![0xff; MAX_INPUT_BYTES];
    let (report, _) = run("uppercase", Some(&most));
    assert!(report.unwrap().output.unwrap() == most);

    // One byte more, and the app doesn't start.
    let (report, logs) = run("hello", Some(&vec![0; MAX_INPUT_BYTES + 1]));
    let err = report.unwrap_err();
    assert!(
        matches!(err, RunError::Host(HostError::InputTooLarge(len)) if len == MAX_INPUT_BYTES + 1),
        "{err:?}"
    );
    assert!(logs.is_empty());
}

#[test]
fn an_output_over_the_limit_is_refused_and_the_one_before_it_stays() {
    let (report, logs) = run("output-limit", None);
    assert_eq!(logs, ["set", "refused"]);
    assert_eq!(report.unwrap().output.unwrap().len(), MAX_OUTPUT_BYTES);
}

#[test]
fn a_buffer_that_is_too_small_gets_the_length_and_no_bytes() {
    // Asks with room for 4 bytes, and gives back those 4 bytes and the answer as a digit.
    let report = run_body(
        "(i32.store8 (i32.const 4)
            (i32.add (i32.const 48) (call $input (i32.const 0) (i32.const 4))))
         (drop (call $output (i32.const 0) (i32.const 5)))",
    );
    assert_eq!(report.unwrap().output.unwrap(), b"\0\0\0\x005");
}

#[test]
fn the_last_output_is_the_one_handed_back() {
    let report = run_body(
        "(drop (call $input (i32.const 0) (i32.const 5)))
         (drop (call $output (i32.const 0) (i32.const 5)))
         (drop (call $output (i32.const 0) (i32.const 4)))",
    );
    assert_eq!(report.unwrap().output.unwrap(), b"hell");
}

#[test]
fn pointers_outside_the_apps_memory_stop_it() {
    for (call, name) in [
        ("$input (i32.const 65532)", "omnirt.input_get"),
        ("$output (i32.const 65532)", "omnirt.output_set"),
    ] {
        let err = run_body(&format!("(drop (call {call} (i32.const 5)))")).unwrap_err();
        assert!(
            matches!(&err, RunError::Host(HostError::OutOfBounds { function }) if *function == name),
            "{err:?}"
        );
    }
}

#[test]
fn nothing_is_left_for_the_next_run() {
    let app = load(&bundle("uppercase", "")).unwrap();
    let with = |input: Option<&[u8]>| {
        let options = RunOptions {
            input: input.map(<[u8]>::to_vec),
            ..Logs::default().options(BTreeSet::new(), &Storage::new())
        };
        app.run(options).unwrap().output
    };
    assert_eq!(with(Some(b"one")).unwrap(), b"ONE");
    assert_eq!(with(None), None);
}

#[test]
fn a_component_reads_its_input_and_sets_its_output() {
    let (report, _) = run("component-io", Some(b"\x00\xffhello"));
    assert_eq!(report.unwrap().output.unwrap(), b"\x00\xffhello");

    let (report, logs) = run("component-io", None);
    assert_eq!(report.unwrap().output, None);
    assert_eq!(logs, ["refused"]);
}
