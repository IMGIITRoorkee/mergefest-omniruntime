//! Counts how many times it has run. Shows the storage capability: the count lives in the
//! app's own storage, which no other app can read.

use openrt_guest::{log, storage};

/// openrt calls this when the app runs.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    // The count is stored as text, e.g. "3". Nothing stored yet means no runs yet.
    let runs: u64 = storage::get(b"runs")
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse().ok())
        .unwrap_or(0)
        + 1;

    if let Err(err) = storage::set(b"runs", runs.to_string().as_bytes()) {
        return log(&format!("Couldn't save the count: {err}"));
    }

    let times = if runs == 1 { "time" } else { "times" };
    log(&format!("This app has run {runs} {times}."));
}
