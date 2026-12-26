//! Memory, fuel and time limits.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use omnirt_host::Storage;
use omnirt_runtime::{LimitExceeded, RunError};

use crate::support::{Logs, bundle, load, storage};

fn run(fixture: &str, limits: &str) -> RunError {
    let app = load(&bundle(fixture, &format!("[limits]\n{limits}\n"))).unwrap();
    app.run(Logs::default().options(BTreeSet::new(), &Storage::new()))
        .unwrap_err()
}

#[test]
fn fuel_stops_an_endless_loop() {
    let err = run("spin", "fuel = 100000");
    assert!(
        matches!(err, RunError::Limit(LimitExceeded::Fuel { limit: 100_000 })),
        "{err}"
    );
}

#[test]
fn the_time_limit_stops_a_loop_that_still_has_fuel() {
    let started = Instant::now();
    let err = run("spin", "timeout_ms = 100\nfuel = 9000000000000");
    assert!(
        matches!(
            err,
            RunError::Limit(LimitExceeded::Timeout { limit_ms: 100 })
        ),
        "{err}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn memory_stops_at_the_limit() {
    let err = run("memory-hog", "memory_mb = 2");
    assert!(
        matches!(err, RunError::Limit(LimitExceeded::Memory { limit, .. }) if limit == 2 * 1024 * 1024),
        "{err}"
    );
}

#[test]
fn storage_stops_at_the_limit_from_app_toml() {
    let run = |limits: &str| {
        let extra = format!("{limits}[capabilities]\nstorage = true\n");
        let app = load(&bundle("storage-limit", &extra)).unwrap();
        let logs = Logs::default();
        app.run(logs.options(storage(), &Storage::new())).unwrap();
        logs.lines()
    };
    assert_eq!(run("[limits]\nstorage_kb = 1\n"), ["stored", "refused"]);
    assert_eq!(run("[limits]\nstorage_kb = 2\n"), ["stored", "stored"]);
    // Without a limit in app.toml, the app gets the default.
    assert_eq!(run(""), ["stored", "stored"]);
}

#[test]
fn a_finished_run_reports_its_peak_memory() {
    let app = load(&bundle("memory-grow", "[limits]\nmemory_mb = 4\n")).unwrap();
    let report = app
        .run(Logs::default().options(BTreeSet::new(), &Storage::new()))
        .unwrap();
    assert_eq!(report.peak_memory_bytes, 1024 * 1024);
}

#[test]
fn the_memory_limit_message_is_in_mib() {
    let err = run("memory-hog", "memory_mb = 2");
    assert_eq!(
        err.to_string(),
        "memory limit exceeded: the app asked for 2.1 MiB, the limit is 2 MiB"
    );
}
