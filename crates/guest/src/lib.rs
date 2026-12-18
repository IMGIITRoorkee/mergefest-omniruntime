//! Write OpenRuntime apps in Rust.
//!
//! An app is a `cdylib` built for `wasm32-unknown-unknown` that exports a `run` function:
//!
//! ```ignore
//! #[unsafe(no_mangle)]
//! pub extern "C" fn run() {
//!     openrt_guest::log("Hello from OpenRuntime!");
//! }
//! ```
//!
//! This crate wraps the `openrt` host functions in safe Rust. On targets other than
//! `wasm32` it still compiles, so the rest of an app can be tested with `cargo test`, but
//! calling these functions there panics.

/// The raw host functions. Use the safe wrappers below instead.
mod sys {
    #[cfg(target_arch = "wasm32")]
    #[link(wasm_import_module = "openrt")]
    unsafe extern "C" {
        pub fn log(ptr: *const u8, len: usize);
        pub fn storage_get(key: *const u8, key_len: usize, buf: *mut u8, buf_len: usize) -> i32;
        pub fn storage_set(
            key: *const u8,
            key_len: usize,
            value: *const u8,
            value_len: usize,
        ) -> i32;
    }

    #[cfg(not(target_arch = "wasm32"))]
    mod outside {
        fn outside() -> ! {
            panic!("openrt-guest functions only work inside an app running on openrt")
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
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub use outside::*;
}

/// Writes one line to the app's log.
pub fn log(message: &str) {
    // SAFETY: the pointer and length describe `message`, which outlives the call.
    unsafe { sys::log(message.as_ptr(), message.len()) }
}

/// The app's own key-value storage. Needs `storage = true` under `[capabilities]` in
/// `app.toml`, and the host must grant it; otherwise these calls stop the app.
pub mod storage {
    use super::sys;

    /// The host refused a write.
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
}
