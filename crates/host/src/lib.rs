//! What apps can call.
//!
//! An app is a WebAssembly module. Everything it can do besides compute comes from the
//! functions it imports from the `omnirt` module, listed in [`FUNCTIONS`]. Nothing else is
//! offered: an app that imports anything else (WASI included) isn't loaded.
//!
//! All parameters and results are `i32`. Pointers and lengths point into the app's
//! exported `memory`, and every one is checked before it's used. Problems an app should
//! handle, such as a full quota, come back as a [`status`] code. Misuse that only a broken
//! or hostile app would commit, such as a pointer outside its memory, stops the app.
//!
//! - [`capabilities`]: who may call what. Every function that needs a capability checks
//!   it first.
//! - [`context`]: who is using the app. Apps see it only through granted data points.
//! - [`storage`]: each app's key-value storage.
//! - [`Clock`]: where the time comes from.
//! - [`fuel`]: what each call costs.
//!
//! The functions are described for app authors in `docs/application-format.md`.

use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use omnirt_manifest::Capability;
use wasmtime::{Caller, Extern, FuncType, Linker, ValType};

pub mod capabilities;
pub mod component;
pub mod context;
pub mod fuel;
pub mod network;
pub mod storage;

pub use capabilities::{CapabilityDenied, Grants};
pub use context::{ExecutionContext, Person};
pub use network::NetworkPolicy;
pub use storage::{AppStorage, Storage, StorageError};

/// The import module every host function lives in.
pub const MODULE: &str = "omnirt";

/// The most log output one run may write, in bytes.
pub const MAX_LOG_BYTES: usize = 1024 * 1024;

/// Status codes that host functions return.
pub mod status {
    /// It worked.
    pub const OK: i32 = 0;
    /// The key isn't set, or the data point has no value for this run.
    pub const NOT_FOUND: i32 = -1;
    /// The app would be storing more than it may.
    pub const QUOTA_EXCEEDED: i32 = -2;
    /// The key is empty or longer than 256 bytes.
    pub const INVALID_KEY: i32 = -3;
    /// The target origin (or resolved IP / redirect target) is not allowed.
    pub const ERR_ORIGIN_DENIED: i32 = -10;
    /// The HTTP method, URL, headers, or body is invalid or exceeds size limits.
    pub const ERR_INVALID_REQUEST: i32 = -11;
    /// The app reached the per-run HTTP request cap.
    pub const ERR_TOO_MANY_REQUESTS: i32 = -12;
    /// The request exceeded the redirect limit.
    pub const ERR_TOO_MANY_REDIRECTS: i32 = -13;
    /// The response headers or body exceeded the size limit.
    pub const ERR_RESPONSE_TOO_LARGE: i32 = -14;
    /// The request timed out or hit the run's wall-clock deadline.
    pub const ERR_TIMEOUT: i32 = -15;
    /// A transport or DNS error occurred.
    pub const ERR_NETWORK: i32 = -16;
}

/// A function an app may import from [`MODULE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostFunction {
    /// The import name.
    pub name: &'static str,
    /// The number of `i32` parameters.
    pub params: usize,
    /// The number of `i32` results: 0 or 1.
    pub results: usize,
    /// The capability needed to call it, if it's always the same one. `data_point_get`
    /// has `None` here: the capability it needs is the data point it's asked for, so it's
    /// checked when it's called.
    pub capability: Option<Capability>,
}

impl HostFunction {
    /// The signature, e.g. `(i32, i32) -> i32`.
    pub fn signature(&self) -> String {
        let params = vec!["i32"; self.params].join(", ");
        match self.results {
            0 => format!("({params})"),
            _ => format!("({params}) -> i32"),
        }
    }

    /// Whether `ty` is this function's type.
    pub fn matches(&self, ty: &FuncType) -> bool {
        ty.params().len() == self.params
            && ty.results().len() == self.results
            && ty
                .params()
                .chain(ty.results())
                .all(|t| matches!(t, ValType::I32))
    }
}

/// Every host function.
pub const FUNCTIONS: &[HostFunction] = &[
    HostFunction {
        name: "log",
        params: 2,
        results: 0,
        capability: None,
    },
    HostFunction {
        name: "storage_get",
        params: 4,
        results: 1,
        capability: Some(Capability::Storage),
    },
    HostFunction {
        name: "storage_set",
        params: 4,
        results: 1,
        capability: Some(Capability::Storage),
    },
    HostFunction {
        name: "storage_delete",
        params: 2,
        results: 1,
        capability: Some(Capability::Storage),
    },
    HostFunction {
        name: "data_point_get",
        params: 4,
        results: 1,
        capability: None,
    },
    HostFunction {
        name: "clock_now",
        params: 0,
        results: 1,
        capability: Some(Capability::Clock),
    },
    HostFunction {
        name: "http_request",
        params: 8,
        results: 1,
        capability: Some(Capability::Network),
    },
    HostFunction {
        name: "http_response_headers",
        params: 2,
        results: 1,
        capability: Some(Capability::Network),
    },
    HostFunction {
        name: "http_response_body",
        params: 2,
        results: 1,
        capability: Some(Capability::Network),
    },
];

/// Looks up a host function by its import name.
pub fn function(name: &str) -> Option<&'static HostFunction> {
    FUNCTIONS.iter().find(|f| f.name == name)
}

/// Receives each line an app logs.
pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Tells the time. The host reads it at most once per run, and only for an app that was
/// granted the clock.
pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// What host functions need to know about the app that is running. One per run.
pub struct HostState {
    grants: Grants,
    storage: Option<AppStorage>,
    context: ExecutionContext,
    log: LogSink,
    logged_bytes: usize,
    clock: Clock,
    /// The time this run was given, once it has asked.
    now: Option<u64>,
    network: network::NetworkState,
}

impl HostState {
    /// State for one run. Give `storage` only if storage was granted; the functions check
    /// `grants` either way. `context` is only ever read one granted data point at a time.
    pub fn new(
        grants: Grants,
        storage: Option<AppStorage>,
        context: ExecutionContext,
        log: LogSink,
        clock: Clock,
    ) -> Self {
        Self {
            grants,
            storage,
            context,
            log,
            logged_bytes: 0,
            clock,
            now: None,
            network: network::NetworkState::default(),
        }
    }

    /// Configures the run's network allowlist and wall-clock deadline.
    pub fn with_network(mut self, policy: NetworkPolicy, deadline: Option<Instant>) -> Self {
        self.network = network::NetworkState::new(policy, deadline);
        self
    }

    /// The time in whole seconds since 1970. It stays the same for the whole run, so an
    /// app can't use it to measure how long something took.
    fn now(&mut self) -> u64 {
        *self.now.get_or_insert_with(|| {
            let since_1970 = (self.clock)().duration_since(UNIX_EPOCH);
            // A host clock set before 1970 gives 0.
            since_1970.map_or(0, |d| d.as_secs())
        })
    }
}

/// A host function was misused. The app is stopped with this error.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// The app doesn't export its memory as `memory`.
    #[error("`{function}` needs the app to export its memory as `memory`")]
    NoMemory {
        /// The function that was called.
        function: &'static str,
    },
    /// A pointer and length reach outside the app's memory.
    #[error("`{function}` was given a pointer outside the app's memory")]
    OutOfBounds {
        /// The function that was called.
        function: &'static str,
    },
    /// A log line is not UTF-8 text.
    #[error("`omnirt.log` was given text that is not valid UTF-8")]
    InvalidUtf8,
    /// The run logged more than [`MAX_LOG_BYTES`].
    #[error("the app logged more than {MAX_LOG_BYTES} bytes")]
    LogLimit,
    /// Storage was granted, but the host didn't provide any.
    #[error("the app was granted storage, but the host has none to give it")]
    NoStorage,
    /// The host could not open or save the app's storage.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// The app asked for a data point omnirt doesn't support.
    #[error(
        "the app asked `omnirt.data_point_get` for `{0}`, which is not a data point omnirt supports (supported: {supported})",
        supported = Capability::data_point_names()
    )]
    UnknownDataPoint(String),
}

impl HostState {
    fn log_line(&mut self, line: &str) -> wasmtime::Result<()> {
        self.logged_bytes += line.len();
        if self.logged_bytes > MAX_LOG_BYTES {
            return Err(HostError::LogLimit.into());
        }
        (self.log)(line);
        Ok(())
    }

    fn read_data_point(&self, name: &str) -> wasmtime::Result<Option<String>> {
        let point = Capability::data_point(name)
            .ok_or_else(|| HostError::UnknownDataPoint(name.to_owned()))?;
        self.grants.require(point, "omnirt.data_point_get")?;
        Ok(self.context.data_point(point).map(str::to_owned))
    }

    fn read_clock(&mut self) -> wasmtime::Result<u64> {
        // The capability check comes before the clock is read.
        self.grants.require(Capability::Clock, "omnirt.clock_now")?;
        Ok(self.now())
    }
}

/// Adds every host function to `linker`. `get` finds the [`HostState`] in the store.
pub fn add_to_linker<T: 'static>(
    linker: &mut Linker<T>,
    get: fn(&mut T) -> &mut HostState,
) -> wasmtime::Result<()> {
    linker.func_wrap(
        MODULE,
        "log",
        move |mut caller: Caller<'_, T>, ptr: i32, len: i32| -> wasmtime::Result<()> {
            const NAME: &str = "omnirt.log";
            fuel::charge(&mut caller, fuel::CALL)?;
            let bytes = read(&mut caller, NAME, ptr, len)?;
            let line = String::from_utf8(bytes).map_err(|_| HostError::InvalidUtf8)?;
            get(caller.data_mut()).log_line(&line)
        },
    )?;

    linker.func_wrap(
        MODULE,
        "storage_get",
        move |mut caller: Caller<'_, T>,
              key_ptr: i32,
              key_len: i32,
              buf_ptr: i32,
              buf_len: i32|
              -> wasmtime::Result<i32> {
            const NAME: &str = "omnirt.storage_get";
            // The capability check comes before anything else.
            let storage = storage(get(caller.data_mut()), NAME)?;
            fuel::charge(&mut caller, fuel::CALL)?;
            let key = read(&mut caller, NAME, key_ptr, key_len)?;
            let Some(value) = storage.get(&key) else {
                return Ok(status::NOT_FOUND);
            };
            // The host has copied the value by now, whether or not it fits.
            fuel::charge(&mut caller, fuel::copying(value.len()))?;
            // Copy the value only if it fits. Either way, return its length, so an app
            // with a buffer that's too small can grow it and ask again.
            if value.len() <= buf_len as u32 as usize {
                write(&mut caller, NAME, buf_ptr, &value)?;
            }
            Ok(i32::try_from(value.len()).unwrap_or(i32::MAX))
        },
    )?;

    linker.func_wrap(
        MODULE,
        "storage_set",
        move |mut caller: Caller<'_, T>,
              key_ptr: i32,
              key_len: i32,
              value_ptr: i32,
              value_len: i32|
              -> wasmtime::Result<i32> {
            const NAME: &str = "omnirt.storage_set";
            // The capability check comes before anything else.
            let storage = storage(get(caller.data_mut()), NAME)?;
            fuel::charge(&mut caller, fuel::CALL)?;
            let key = read(&mut caller, NAME, key_ptr, key_len)?;
            let value = read(&mut caller, NAME, value_ptr, value_len)?;
            fuel::charge(&mut caller, fuel::changing_storage(storage.used_bytes()))?;
            storage
                .set(&key, &value)
                .map_or_else(storage_error, |()| Ok(status::OK))
        },
    )?;

    linker.func_wrap(
        MODULE,
        "storage_delete",
        move |mut caller: Caller<'_, T>, key_ptr: i32, key_len: i32| -> wasmtime::Result<i32> {
            const NAME: &str = "omnirt.storage_delete";
            let storage = storage(get(caller.data_mut()), NAME)?;
            fuel::charge(&mut caller, fuel::CALL)?;
            let key = read(&mut caller, NAME, key_ptr, key_len)?;
            fuel::charge(&mut caller, fuel::changing_storage(storage.used_bytes()))?;
            storage
                .delete(&key)
                .map_or_else(storage_error, |deleted| Ok(i32::from(deleted)))
        },
    )?;

    linker.func_wrap(
        MODULE,
        "data_point_get",
        move |mut caller: Caller<'_, T>,
              name_ptr: i32,
              name_len: i32,
              buf_ptr: i32,
              buf_len: i32|
              -> wasmtime::Result<i32> {
            const NAME: &str = "omnirt.data_point_get";
            fuel::charge(&mut caller, fuel::CALL)?;
            // Which capability is needed depends on the name, so read it first. Reading
            // the app's own memory is safe; nothing about the person is touched until the
            // capability check below has passed.
            let name = read(&mut caller, NAME, name_ptr, name_len)?;
            let name = String::from_utf8_lossy(&name);
            let Some(value) = get(caller.data_mut()).read_data_point(&name)? else {
                return Ok(status::NOT_FOUND);
            };
            fuel::charge(&mut caller, fuel::copying(value.len()))?;
            // As with storage_get: copy the value only if it fits, and return its length
            // either way.
            if value.len() <= buf_len as u32 as usize {
                write(&mut caller, NAME, buf_ptr, value.as_bytes())?;
            }
            Ok(i32::try_from(value.len()).unwrap_or(i32::MAX))
        },
    )?;

    linker.func_wrap(
        MODULE,
        "clock_now",
        move |mut caller: Caller<'_, T>| -> wasmtime::Result<i32> {
            let seconds = get(caller.data_mut()).read_clock()?;
            fuel::charge(&mut caller, fuel::CALL)?;
            // The app reads the bits as unsigned, like a length.
            Ok(u32::try_from(seconds).unwrap_or(u32::MAX) as i32)
        },
    )?;
    linker.func_wrap(
        MODULE,
        "http_request",
        move |mut caller: Caller<'_, T>,
              method_ptr: i32,
              method_len: i32,
              url_ptr: i32,
              url_len: i32,
              headers_ptr: i32,
              headers_len: i32,
              body_ptr: i32,
              body_len: i32|
              -> wasmtime::Result<i32> {
            const NAME: &str = "omnirt.http_request";
            // The capability check comes before anything else.
            get(caller.data_mut())
                .grants
                .require(Capability::Network, NAME)?;
            let method = read(&mut caller, NAME, method_ptr, method_len)?;
            let url = read(&mut caller, NAME, url_ptr, url_len)?;
            let headers = read(&mut caller, NAME, headers_ptr, headers_len)?;
            let body = read(&mut caller, NAME, body_ptr, body_len)?;
            Ok(get(caller.data_mut())
                .network
                .send_request(&method, &url, &headers, &body))
        },
    )?;

    linker.func_wrap(
        MODULE,
        "http_response_headers",
        move |mut caller: Caller<'_, T>, buf_ptr: i32, buf_len: i32| -> wasmtime::Result<i32> {
            const NAME: &str = "omnirt.http_response_headers";
            get(caller.data_mut())
                .grants
                .require(Capability::Network, NAME)?;
            let Some(bytes) = get(caller.data_mut())
                .network
                .last_response
                .as_ref()
                .map(|r| r.headers.clone())
            else {
                return Ok(status::NOT_FOUND);
            };
            if bytes.len() <= buf_len as u32 as usize {
                write(&mut caller, NAME, buf_ptr, &bytes)?;
            }
            Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
        },
    )?;

    linker.func_wrap(
        MODULE,
        "http_response_body",
        move |mut caller: Caller<'_, T>, buf_ptr: i32, buf_len: i32| -> wasmtime::Result<i32> {
            const NAME: &str = "omnirt.http_response_body";
            get(caller.data_mut())
                .grants
                .require(Capability::Network, NAME)?;
            let Some(bytes) = get(caller.data_mut())
                .network
                .last_response
                .as_ref()
                .map(|r| r.body.clone())
            else {
                return Ok(status::NOT_FOUND);
            };
            if bytes.len() <= buf_len as u32 as usize {
                write(&mut caller, NAME, buf_ptr, &bytes)?;
            }
            Ok(i32::try_from(bytes.len()).unwrap_or(i32::MAX))
        },
    )?;

    Ok(())
}

fn storage_error(error: StorageError) -> wasmtime::Result<i32> {
    match error {
        StorageError::InvalidKey => Ok(status::INVALID_KEY),
        StorageError::QuotaExceeded => Ok(status::QUOTA_EXCEEDED),
        error => Err(HostError::Storage(error).into()),
    }
}

/// The capability check for storage functions.
fn storage(state: &mut HostState, function: &'static str) -> wasmtime::Result<AppStorage> {
    state.grants.require(Capability::Storage, function)?;
    state
        .storage
        .clone()
        .ok_or_else(|| HostError::NoStorage.into())
}

/// The app's exported memory.
fn memory<T>(
    caller: &mut Caller<'_, T>,
    function: &'static str,
) -> wasmtime::Result<wasmtime::Memory> {
    caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or_else(|| HostError::NoMemory { function }.into())
}

/// The bytes `ptr..ptr + len` of a memory of `size` bytes, if they fit.
fn range(ptr: i32, len: i32, size: usize) -> Option<std::ops::Range<usize>> {
    // Pointers and lengths are unsigned in wasm32; read the bits that way.
    let start = ptr as u32 as usize;
    let end = start.checked_add(len as u32 as usize)?;
    (end <= size).then_some(start..end)
}

/// Copies `len` bytes at `ptr` out of the app's memory, and charges for them first.
fn read<T>(
    caller: &mut Caller<'_, T>,
    function: &'static str,
    ptr: i32,
    len: i32,
) -> wasmtime::Result<Vec<u8>> {
    let memory = memory(caller, function)?;
    let size = memory.data_size(&*caller);
    let range = range(ptr, len, size).ok_or(HostError::OutOfBounds { function })?;
    fuel::charge(&mut *caller, fuel::copying(range.len()))?;
    Ok(memory.data(&*caller)[range].to_vec())
}

/// Copies `bytes` into the app's memory at `ptr`.
fn write<T>(
    caller: &mut Caller<'_, T>,
    function: &'static str,
    ptr: i32,
    bytes: &[u8],
) -> wasmtime::Result<()> {
    let memory = memory(caller, function)?;
    let data = memory.data_mut(&mut *caller);
    let len = i32::try_from(bytes.len()).unwrap_or(i32::MAX);
    let range = range(ptr, len, data.len()).ok_or(HostError::OutOfBounds { function })?;
    data[range].copy_from_slice(bytes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasmtime::{Config, Engine, Module, Store};

    #[test]
    fn pointers_outside_the_apps_memory_are_refused() {
        // Asks the host to log 100 bytes starting 10 bytes before the end of its memory.
        let wat = r#"(module
            (import "omnirt" "log" (func $log (param i32 i32)))
            (memory (export "memory") 1)
            (func (export "run") (call $log (i32.const 65526) (i32.const 100))))"#;
        let engine = Engine::new(Config::new().consume_fuel(true)).unwrap();
        let module = Module::new(&engine, wat::parse_str(wat).unwrap()).unwrap();
        let mut linker = Linker::new(&engine);
        add_to_linker(&mut linker, |state: &mut HostState| state).unwrap();
        let log: LogSink = Arc::new(|line: &str| panic!("nothing should be logged, got {line}"));
        let mut store = Store::new(
            &engine,
            HostState::new(
                Grants::default(),
                None,
                ExecutionContext::default(),
                log,
                Arc::new(SystemTime::now),
            ),
        );
        store.set_fuel(1_000_000).unwrap();
        let instance = linker.instantiate(&mut store, &module).unwrap();
        let run = instance
            .get_typed_func::<(), ()>(&mut store, "run")
            .unwrap();

        let err = run.call(&mut store, ()).unwrap_err();

        assert!(
            matches!(
                err.downcast_ref::<HostError>(),
                Some(HostError::OutOfBounds { .. })
            ),
            "{err:?}"
        );
    }

    #[test]
    fn the_time_stays_the_same_for_the_whole_run() {
        // Each reading of this clock is an hour after the one before.
        let hours = std::sync::atomic::AtomicU64::new(1);
        let clock: Clock = Arc::new(move || {
            let hour = hours.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            UNIX_EPOCH + std::time::Duration::from_secs(hour * 3600)
        });
        let state = || {
            HostState::new(
                Grants::default(),
                None,
                ExecutionContext::default(),
                Arc::new(|_: &str| {}),
                clock.clone(),
            )
        };

        let mut first = state();
        assert_eq!((first.now(), first.now()), (3600, 3600));
        // The next run gets the time again.
        assert_eq!(state().now(), 7200);
    }
}
