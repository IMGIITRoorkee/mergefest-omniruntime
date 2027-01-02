//! Write OmniRuntime apps in Rust.
//!
//! An app is a `cdylib` built for `wasm32-unknown-unknown` that exports a `run` function:
//!
//! ```ignore
//! #[unsafe(no_mangle)]
//! pub extern "C" fn run() {
//!     omnirt_guest::log("Hello from OmniRuntime!");
//! }
//! ```
//!
//! This crate wraps the `omnirt` host functions in safe Rust. On targets other than
//! `wasm32` it still compiles, so the rest of an app can be tested with `cargo test`, but
//! calling these functions there panics.

/// The raw host functions. Use the safe wrappers below instead.
mod sys {
    #[cfg(target_arch = "wasm32")]
    #[link(wasm_import_module = "omnirt")]
    unsafe extern "C" {
        pub fn log(ptr: *const u8, len: usize);
        pub fn storage_get(key: *const u8, key_len: usize, buf: *mut u8, buf_len: usize) -> i32;
        pub fn storage_set(
            key: *const u8,
            key_len: usize,
            value: *const u8,
            value_len: usize,
        ) -> i32;
        pub fn storage_delete(key: *const u8, key_len: usize) -> i32;
        pub fn data_point_get(
            name: *const u8,
            name_len: usize,
            buf: *mut u8,
            buf_len: usize,
        ) -> i32;
        pub fn clock_now() -> u32;
        pub fn input_get(buf: *mut u8, buf_len: usize) -> i32;
        pub fn output_set(ptr: *const u8, len: usize) -> i32;
    }

    #[cfg(not(target_arch = "wasm32"))]
    mod outside {
        fn outside() -> ! {
            panic!("omnirt-guest functions only work inside an app running on omnirt")
        }
        pub unsafe fn log(_: *const u8, _: usize) {
            outside()
        }
        pub unsafe fn storage_get(_: *const u8, _: usize, _: *mut u8, _: usize) -> i32 {
            outside()
        }
        pub unsafe fn storage_set(_: *const u8, _: usize, _: *const u8, _: usize) -> i32 {
            outside()
        }
        pub unsafe fn storage_delete(_: *const u8, _: usize) -> i32 {
            outside()
        }
        pub unsafe fn data_point_get(_: *const u8, _: usize, _: *mut u8, _: usize) -> i32 {
            outside()
        }
        pub unsafe fn clock_now() -> u32 {
            outside()
        }
        pub unsafe fn input_get(_: *mut u8, _: usize) -> i32 {
            outside()
        }
        pub unsafe fn output_set(_: *const u8, _: usize) -> i32 {
            outside()
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub use outside::*;
}

/// Writes one line to the app's log.
pub fn log(message: &str) {
    // SAFETY: the pointer and length describe `message`, which outlives the call.
    unsafe { sys::log(message.as_ptr(), message.len()) }
}

/// Reads the input this run was given, such as the file in `omnirt run --input FILE`.
/// Returns `None` if there isn't one. An empty input is `Some` with no bytes.
pub fn input() -> Option<Vec<u8>> {
    let mut buf = vec![0u8; 1024];
    loop {
        // SAFETY: the pointer and length describe a live buffer, and the host writes at most
        // `buf.len()` bytes.
        let n = unsafe { sys::input_get(buf.as_mut_ptr(), buf.len()) };
        // -1 means there is no input.
        let len = usize::try_from(n).ok()?;
        if len <= buf.len() {
            buf.truncate(len);
            return Some(buf);
        }
        // The buffer was too small, so nothing was copied. Grow it and ask again.
        buf.resize(len, 0);
    }
}

/// Sets the output this run hands back. Each run has one output, so setting it again
/// replaces it. If the output is too big, the one set before stays.
pub fn set_output(output: &[u8]) -> Result<(), OutputError> {
    // SAFETY: the pointer and length describe `output`, which outlives the call.
    match unsafe { sys::output_set(output.as_ptr(), output.len()) } {
        0 => Ok(()),
        -2 => Err(OutputError::TooLarge),
        other => Err(OutputError::Unknown(other)),
    }
}

/// The host refused an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputError {
    /// The output is over 1 MiB.
    TooLarge,
    /// A status code this version of the crate doesn't know.
    Unknown(i32),
}

impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge => f.write_str("the output is over 1 MiB"),
            Self::Unknown(code) => write!(f, "setting the output failed with status {code}"),
        }
    }
}

impl std::error::Error for OutputError {}

/// The app's own key-value storage. Needs `storage = true` under `[capabilities]` in
/// `app.toml`, and the host must grant it; otherwise these calls stop the app.
pub mod storage {
    use super::sys;

    /// The host refused a storage change.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum StorageError {
        /// The app would be storing more than the host allows.
        QuotaExceeded,
        /// The key is empty or longer than 256 bytes.
        InvalidKey,
        /// A status code this version of the crate doesn't know.
        Unknown(i32),
    }

    impl std::fmt::Display for StorageError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::QuotaExceeded => f.write_str("storage quota exceeded"),
                Self::InvalidKey => f.write_str("the key is empty or longer than 256 bytes"),
                Self::Unknown(code) => write!(f, "storage failed with status {code}"),
            }
        }
    }

    impl std::error::Error for StorageError {}

    /// Reads `key`, or `None` if it isn't set.
    pub fn get(key: &[u8]) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; 64];
        loop {
            // SAFETY: both pointers and lengths describe live buffers, and the host
            // writes at most `buf.len()` bytes.
            let n =
                unsafe { sys::storage_get(key.as_ptr(), key.len(), buf.as_mut_ptr(), buf.len()) };
            // -1 means the key isn't set.
            let len = usize::try_from(n).ok()?;
            if len <= buf.len() {
                buf.truncate(len);
                return Some(buf);
            }
            // The buffer was too small, so nothing was copied. Grow it and ask again.
            buf.resize(len, 0);
        }
    }

    /// Sets `key` to `value`.
    pub fn set(key: &[u8], value: &[u8]) -> Result<(), StorageError> {
        // SAFETY: both pointers and lengths describe live buffers.
        let n = unsafe { sys::storage_set(key.as_ptr(), key.len(), value.as_ptr(), value.len()) };
        match n {
            0 => Ok(()),
            -2 => Err(StorageError::QuotaExceeded),
            -3 => Err(StorageError::InvalidKey),
            other => Err(StorageError::Unknown(other)),
        }
    }

    /// Removes `key`. Returns `true` if the key existed and `false` if it was missing.
    /// Empty keys and keys longer than 256 bytes return [`StorageError::InvalidKey`].
    pub fn delete(key: &[u8]) -> Result<bool, StorageError> {
        // SAFETY: the pointer and length describe `key`, which outlives the call.
        match unsafe { sys::storage_delete(key.as_ptr(), key.len()) } {
            1 => Ok(true),
            0 => Ok(false),
            -3 => Err(StorageError::InvalidKey),
            other => Err(StorageError::Unknown(other)),
        }
    }
}

/// The current date and time. Needs `clock = true` under `[capabilities]` in `app.toml`,
/// and the host must grant it (`omnirt run --grant clock`); otherwise the call stops the
/// app.
pub mod clock {
    /// Whole seconds since 1970-01-01 00:00 UTC. Every call in one run gives the same time.
    pub fn unix_seconds() -> u64 {
        // SAFETY: the function takes no pointers.
        u64::from(unsafe { super::sys::clock_now() })
    }
}

/// Reads a data point about the person using the app, by its Omniport name, such as
/// `"person.full_name"`. Returns `None` if the run has no person, or the person has no value
/// for it.
///
/// The app must list the data point in `data_points = [...]` under `[capabilities]` in
/// `app.toml`, and the host must grant it (`omnirt run --grant person.full_name`).
/// Otherwise the call stops the app, as it does for a data point omnirt doesn't support.
pub fn data_point(name: &str) -> Option<String> {
    let mut buf = vec![0u8; 64];
    loop {
        // SAFETY: both pointers and lengths describe live buffers, and the host writes at
        // most `buf.len()` bytes.
        let n =
            unsafe { sys::data_point_get(name.as_ptr(), name.len(), buf.as_mut_ptr(), buf.len()) };
        // -1 means there is no value.
        let len = usize::try_from(n).ok()?;
        if len <= buf.len() {
            buf.truncate(len);
            return String::from_utf8(buf).ok();
        }
        // The buffer was too small, so nothing was copied. Grow it and ask again.
        buf.resize(len, 0);
    }
}

/// Data points about the person using the app. Each needs its own grant: see
/// [`data_point`].
pub mod person {
    /// The person's full name: data point `person.full_name`.
    pub fn full_name() -> Option<String> {
        super::data_point("person.full_name")
    }
}
