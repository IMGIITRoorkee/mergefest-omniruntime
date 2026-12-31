//! Gives back the text it's given, in capital letters.
//!
//! Shows input and output: the text comes from `omnirt run --input FILE`, and what the app
//! sets as its output is printed. Neither needs a capability.

use omnirt_guest::{input, log, set_output};

/// omnirt calls this when the app runs.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    let Some(bytes) = input() else {
        return log("Give me some text: omnirt run --input FILE");
    };
    // The input can be any bytes, so check that it's text.
    let Ok(text) = String::from_utf8(bytes) else {
        return log("The input isn't UTF-8 text.");
    };
    // Some letters take more bytes as capitals, so the output can be bigger than the input.
    if let Err(err) = set_output(text.to_uppercase().as_bytes()) {
        log(&format!("Couldn't give back the text: {err}."));
    }
}
