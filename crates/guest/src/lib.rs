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
        pub fn http_request(
            method_ptr: *const u8,
            method_len: usize,
            url_ptr: *const u8,
            url_len: usize,
            headers_ptr: *const u8,
            headers_len: usize,
            body_ptr: *const u8,
            body_len: usize,
        ) -> i32;
        pub fn http_response_headers(buf: *mut u8, buf_len: usize) -> i32;
        pub fn http_response_body(buf: *mut u8, buf_len: usize) -> i32;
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
        #[allow(clippy::too_many_arguments)]
        pub unsafe fn http_request(
            _: *const u8,
            _: usize,
            _: *const u8,
            _: usize,
            _: *const u8,
            _: usize,
            _: *const u8,
            _: usize,
        ) -> i32 {
            outside()
        }
        pub unsafe fn http_response_headers(_: *mut u8, _: usize) -> i32 {
            outside()
        }
        pub unsafe fn http_response_body(_: *mut u8, _: usize) -> i32 {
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

/// Outbound HTTP requests to origins allowed by both `app.toml` (`capabilities.network`)
/// and the host (`--grant network --allow-origin ...`).
pub mod http {
    use super::sys;

    /// An HTTP request method.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Method {
        /// `GET`
        Get,
        /// `POST`
        Post,
        /// `PUT`
        Put,
        /// `PATCH`
        Patch,
        /// `DELETE`
        Delete,
        /// `HEAD`
        Head,
    }

    impl Method {
        /// The uppercase HTTP method name.
        pub fn as_str(self) -> &'static str {
            match self {
                Self::Get => "GET",
                Self::Post => "POST",
                Self::Put => "PUT",
                Self::Patch => "PATCH",
                Self::Delete => "DELETE",
                Self::Head => "HEAD",
            }
        }
    }

    /// An outbound HTTP request.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Request {
        /// The HTTP method.
        pub method: Method,
        /// The absolute request URL.
        pub url: String,
        /// Request headers as `(name, value)` pairs.
        pub headers: Vec<(String, String)>,
        /// Raw request body bytes.
        pub body: Vec<u8>,
    }

    impl Request {
        /// Creates a request with `method` and `url`, no headers, and an empty body.
        pub fn new(method: Method, url: impl Into<String>) -> Self {
            Self {
                method,
                url: url.into(),
                headers: Vec::new(),
                body: Vec::new(),
            }
        }

        /// Creates a `GET` request.
        pub fn get(url: impl Into<String>) -> Self {
            Self::new(Method::Get, url)
        }

        /// Creates a `POST` request.
        pub fn post(url: impl Into<String>) -> Self {
            Self::new(Method::Post, url)
        }

        /// Appends a request header.
        pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
            self.headers.push((name.into(), value.into()));
            self
        }

        /// Sets the request body.
        pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
            self.body = body.into();
            self
        }
    }

    /// An HTTP response from the host.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Response {
        /// HTTP status code (e.g. `200`, `404`).
        pub status: u16,
        /// Response headers as `(lowercase_name, value)` pairs.
        pub headers: Vec<(String, String)>,
        /// Raw response body bytes.
        pub body: Vec<u8>,
    }

    impl Response {
        /// Returns the response body as UTF-8 text.
        pub fn text(&self) -> Result<&str, std::str::Utf8Error> {
            std::str::from_utf8(&self.body)
        }

        /// Returns the first header matching `name` (case-insensitive).
        pub fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }
    }

    /// Why an HTTP request failed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum HttpError {
        /// The origin (or resolved IP / redirect target) is not allowed.
        OriginDenied,
        /// The method, URL, headers, or body is invalid or exceeds size limits.
        InvalidRequest,
        /// The app reached the per-run HTTP request limit.
        TooManyRequests,
        /// The request exceeded the redirect limit.
        TooManyRedirects,
        /// The response headers or body exceeded the size limit.
        ResponseTooLarge,
        /// The request timed out or hit the run's wall-clock deadline.
        Timeout,
        /// A transport or DNS error occurred.
        Network,
        /// A status code this version of the crate doesn't know.
        Unknown(i32),
    }

    impl std::fmt::Display for HttpError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::OriginDenied => f.write_str("origin denied by network policy"),
                Self::InvalidRequest => f.write_str("invalid HTTP request"),
                Self::TooManyRequests => f.write_str("per-run HTTP request limit exceeded"),
                Self::TooManyRedirects => f.write_str("too many HTTP redirects"),
                Self::ResponseTooLarge => f.write_str("HTTP response exceeded size limit"),
                Self::Timeout => f.write_str("HTTP request timed out"),
                Self::Network => f.write_str("network error"),
                Self::Unknown(code) => write!(f, "HTTP request failed with status {code}"),
            }
        }
    }

    impl std::error::Error for HttpError {}

    /// Sends a `GET` request to `url`.
    pub fn get(url: &str) -> Result<Response, HttpError> {
        send(&Request::get(url))
    }

    /// Sends `req` and reads the buffered response headers and body.
    pub fn send(req: &Request) -> Result<Response, HttpError> {
        let method = req.method.as_str();
        let mut header_wire = String::new();
        for (name, value) in &req.headers {
            if name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
                return Err(HttpError::InvalidRequest);
            }
            header_wire.push_str(name);
            header_wire.push_str(": ");
            header_wire.push_str(value);
            header_wire.push('\n');
        }

        // SAFETY: all pointers and lengths describe live buffers for the duration of the call.
        let code = unsafe {
            sys::http_request(
                method.as_ptr(),
                method.len(),
                req.url.as_ptr(),
                req.url.len(),
                header_wire.as_ptr(),
                header_wire.len(),
                req.body.as_ptr(),
                req.body.len(),
            )
        };
        if code < 0 {
            return Err(match code {
                -10 => HttpError::OriginDenied,
                -11 => HttpError::InvalidRequest,
                -12 => HttpError::TooManyRequests,
                -13 => HttpError::TooManyRedirects,
                -14 => HttpError::ResponseTooLarge,
                -15 => HttpError::Timeout,
                -16 => HttpError::Network,
                other => HttpError::Unknown(other),
            });
        }

        let status = u16::try_from(code).map_err(|_| HttpError::Unknown(code))?;
        let raw_headers = read_buffer(|ptr, len| unsafe { sys::http_response_headers(ptr, len) });
        let body = read_buffer(|ptr, len| unsafe { sys::http_response_body(ptr, len) });
        let headers = parse_response_headers(&raw_headers);
        Ok(Response {
            status,
            headers,
            body,
        })
    }

    fn read_buffer(mut call: impl FnMut(*mut u8, usize) -> i32) -> Vec<u8> {
        let mut buf = vec![0u8; 256];
        loop {
            let n = call(buf.as_mut_ptr(), buf.len());
            let Ok(len) = usize::try_from(n) else {
                return Vec::new();
            };
            if len <= buf.len() {
                buf.truncate(len);
                return buf;
            }
            buf.resize(len, 0);
        }
    }

    fn parse_response_headers(raw: &[u8]) -> Vec<(String, String)> {
        let text = String::from_utf8_lossy(raw);
        let mut out = Vec::new();
        for line in text.split('\n') {
            if let Some((name, value)) = line.split_once(':') {
                out.push((name.trim().to_owned(), value.trim().to_owned()));
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn request_builder_and_response_helpers_work() {
            let req = Request::post("https://api.example.com/items")
                .header("Accept", "application/json")
                .body(b"hello".to_vec());
            assert_eq!(req.method, Method::Post);
            assert_eq!(
                req.headers,
                vec![("Accept".into(), "application/json".into())]
            );
            assert_eq!(req.body, b"hello");

            let headers = parse_response_headers(b"content-type: text/plain\nx-foo: bar\n");
            let resp = Response {
                status: 200,
                headers,
                body: b"ok".to_vec(),
            };
            assert_eq!(resp.text().unwrap(), "ok");
            assert_eq!(resp.header("Content-Type"), Some("text/plain"));
            assert_eq!(resp.header("X-Missing"), None);
        }
    }
}
