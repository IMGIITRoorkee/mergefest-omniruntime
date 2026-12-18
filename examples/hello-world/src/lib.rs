//! The smallest OpenRuntime app: it logs one line.

/// openrt calls this when the app runs.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    openrt_guest::log("Hello from OpenRuntime!");
}
