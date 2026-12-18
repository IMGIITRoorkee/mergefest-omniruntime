//! Memory, fuel and time limits.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use openrt_host::Storage;
use openrt_runtime::{LimitExceeded, RunError};

use crate::support::{Logs, bundle, load};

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
