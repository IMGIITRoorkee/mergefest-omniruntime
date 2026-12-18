//! Loads apps and runs them.
//!
//! ```no_run
//! use openrt_bundle::Bundle;
//! use openrt_runtime::{RunOptions, Runtime};
//!
//! let runtime = Runtime::new()?;
//! let bundle = Bundle::read_path("hello-world-0.1.0.ort")?;
//! let app = runtime.load(&bundle)?;
//! let report = app.run(RunOptions::default())?;
//! println!("used {} fuel", report.fuel_used);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! [`Runtime::load`] compiles the module once and checks that it only imports functions
//! the host offers. [`App::run`] then makes a fresh, limited instance for every run, so
//! runs share nothing except what the app keeps in storage.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openrt_bundle::Bundle;
use openrt_host::{CapabilityDenied, Grants, HostError, HostState, LogSink, Storage};
use openrt_manifest::{Capability, Manifest};
use wasmtime::{Engine, ExternType, InstancePre, Linker, Module, Store, Trap};

mod sandbox;

use sandbox::{EpochTicker, MemoryLimiter};
pub use sandbox::{LimitExceeded, Limits};

/// The function every app exports. openrt calls it once per run.
pub const ENTRY_EXPORT: &str = "run";

/// The runtime couldn't start.
#[derive(Debug, thiserror::Error)]
#[error("couldn't start the runtime: {0}")]
pub struct RuntimeError(String);

/// An app couldn't be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The entry is not a valid WebAssembly binary.
    #[error("the entry is not a valid WebAssembly module: {0}")]
    InvalidModule(String),
    /// The module imports something the host doesn't offer.
    #[error(
        "the module imports `{module}.{name}`, which openrt doesn't offer (see docs/application-format.md)"
    )]
    UnknownImport {
        /// The import module.
        module: String,
        /// The import name.
        name: String,
    },
    /// The module imports a host function with the wrong type.
    #[error("the module imports `openrt.{name}` with the wrong type: it should be {expected}")]
    WrongImportType {
        /// The function.
        name: String,
        /// Its real signature.
        expected: String,
    },
    /// A required export is missing or has the wrong type.
    #[error("the module must export {0}")]
    MissingExport(&'static str),
}

/// A run failed.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The app went over a limit.
    #[error("{0}")]
    Limit(#[from] LimitExceeded),
    /// The app called a host function it wasn't granted.
    #[error("{0}")]
    CapabilityDenied(#[from] CapabilityDenied),
    /// The app misused a host function.
    #[error("{0}")]
    Host(#[from] HostError),
    /// The app stopped with an error of its own, e.g. a panic.
    #[error("the app crashed: {0}")]
    Crashed(String),
}

/// How to run an app this time.
#[derive(Clone)]
pub struct RunOptions {
    /// The capabilities the host is willing to give. The app gets those it also asked
    /// for in `app.toml`. Defaults to none.
    pub allowed: BTreeSet<Capability>,
    /// The storage the app's data lives in. Defaults to new, empty storage.
    pub storage: Storage,
    /// Where log lines go. Defaults to standard output.
    pub log: LogSink,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            allowed: BTreeSet::new(),
            storage: Storage::new(),
            log: Arc::new(|line: &str| println!("{line}")),
        }
    }
}

/// What happened in a run that finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    /// The capabilities the app could use.
    pub granted: Grants,
    /// The fuel the run used.
    pub fuel_used: u64,
    /// How long the run took.
    pub elapsed: Duration,
}

/// What each run's store holds.
struct RunData {
    host: HostState,
    limiter: MemoryLimiter,
}

/// Loads and runs apps.
pub struct Runtime {
    engine: Engine,
    // Ticks the clock for time limits. Stops when the runtime and its apps are dropped.
    ticker: Arc<EpochTicker>,
}

impl Runtime {
    /// Starts a runtime.
    pub fn new() -> Result<Self, RuntimeError> {
        let engine = sandbox::engine().map_err(|e| RuntimeError(e.to_string()))?;
        let ticker = EpochTicker::start(&engine).map_err(|e| RuntimeError(e.to_string()))?;
        Ok(Self {
            engine,
            ticker: Arc::new(ticker),
        })
    }

    /// Loads the app in a checked bundle.
    pub fn load(&self, bundle: &Bundle) -> Result<App, LoadError> {
        let manifest = bundle.manifest().clone();
        // `from_binary` refuses the text format, so only real binaries are run.
        let module = Module::from_binary(&self.engine, bundle.wasm())
            .map_err(|e| LoadError::InvalidModule(format!("{e:#}")))?;

        // Every import must be a host function, with the right type.
        let mut uses_host = false;
        for import in module.imports() {
            let function = openrt_host::function(import.name())
                .filter(|_| import.module() == openrt_host::MODULE)
                .ok_or_else(|| LoadError::UnknownImport {
                    module: import.module().to_owned(),
                    name: import.name().to_owned(),
                })?;
            if !matches!(import.ty(), ExternType::Func(ty) if function.matches(&ty)) {
                return Err(LoadError::WrongImportType {
                    name: function.name.to_owned(),
                    expected: function.signature(),
                });
            }
            uses_host = true;
        }

        let has_run = matches!(
            module.get_export(ENTRY_EXPORT),
            Some(ExternType::Func(ty)) if ty.params().len() == 0 && ty.results().len() == 0
        );
        if !has_run {
            return Err(LoadError::MissingExport(
                "a function `run` that takes and returns nothing",
            ));
        }
        let has_memory = matches!(module.get_export("memory"), Some(ExternType::Memory(_)));
        if uses_host && !has_memory {
            return Err(LoadError::MissingExport(
                "its memory as `memory`, so host functions can read their arguments",
            ));
        }

        let mut linker = Linker::new(&self.engine);
        openrt_host::add_to_linker(&mut linker, |data: &mut RunData| &mut data.host)
            .and_then(|()| linker.instantiate_pre(&module))
            .map(|pre| App {
                engine: self.engine.clone(),
                _ticker: self.ticker.clone(),
                manifest,
                pre,
            })
            .map_err(|e| LoadError::InvalidModule(format!("{e:#}")))
    }
}

/// A loaded app, ready to run any number of times.
pub struct App {
    engine: Engine,
    _ticker: Arc<EpochTicker>,
    manifest: Manifest,
    pre: InstancePre<RunData>,
}

impl App {
    /// The app's manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The limits each run gets, from `app.toml`.
    pub fn limits(&self) -> Limits {
        let limits = &self.manifest.limits;
        Limits {
            memory_bytes: limits.memory_mb as usize * 1024 * 1024,
            fuel: limits.fuel,
            timeout: Duration::from_millis(limits.timeout_ms),
        }
    }

    /// Runs the app once, in a new instance.
    pub fn run(&self, options: RunOptions) -> Result<RunReport, RunError> {
        let granted = Grants::new(&self.manifest.capabilities, &options.allowed);
        let storage = granted
            .allows(Capability::Storage)
            .then(|| options.storage.for_app(&self.manifest.name));
        let limits = self.limits();
        let data = RunData {
            host: HostState::new(granted.clone(), storage, options.log),
            limiter: MemoryLimiter {
                limit: limits.memory_bytes,
            },
        };

        let started = Instant::now();
        let mut store = Store::new(&self.engine, data);
        store.limiter(|data| &mut data.limiter);
        store
            .set_fuel(limits.fuel)
            .map_err(|e| classify(e, &limits))?;
        // The clock starts now.
        store.set_epoch_deadline(sandbox::deadline_ticks(limits.timeout));
        store.epoch_deadline_trap();

        let instance = self
            .pre
            .instantiate(&mut store)
            .map_err(|e| classify(e, &limits))?;
        let run = instance
            .get_typed_func::<(), ()>(&mut store, ENTRY_EXPORT)
            .map_err(|e| classify(e, &limits))?;
        run.call(&mut store, ()).map_err(|e| classify(e, &limits))?;

        Ok(RunReport {
            granted,
            fuel_used: limits.fuel - store.get_fuel().unwrap_or(0),
            elapsed: started.elapsed(),
        })
    }
}

/// Works out what went wrong from an error Wasmtime returned.
fn classify(error: wasmtime::Error, limits: &Limits) -> RunError {
    if let Some(exceeded) = sandbox::limit_exceeded(&error, limits) {
        return RunError::Limit(exceeded);
    }
    if let Some(denied) = error.downcast_ref::<CapabilityDenied>() {
        return RunError::CapabilityDenied(denied.clone());
    }
    match error.downcast::<HostError>() {
        Ok(host) => RunError::Host(host),
        Err(error) => match error.downcast_ref::<Trap>() {
            Some(trap) => RunError::Crashed(trap.to_string()),
            None => RunError::Crashed(format!("{error:#}")),
        },
    }
}
