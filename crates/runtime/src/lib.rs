//! Loads apps and runs them.
//!
//! ```no_run
//! use omnirt_bundle::Bundle;
//! use omnirt_runtime::{RunOptions, Runtime};
//!
//! let runtime = Runtime::new()?;
//! let bundle = Bundle::read_path("hello_world-0.1.0.omni")?;
//! let app = runtime.load(&bundle)?;
//! let report = app.run(RunOptions::default())?;
//! println!("used {} fuel", report.fuel_used);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! [`Runtime::load`] compiles the module once and checks that it only imports functions
//! the host offers and declares the capabilities its imports need. [`App::run`] then
//! makes a fresh, limited instance for every run, so runs share nothing except what
//! the app keeps in storage.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use omnirt_bundle::Bundle;
use omnirt_host::{
    CapabilityDenied, Clock, ExecutionContext, Grants, HostError, HostState, LogSink,
    NetworkPolicy, Storage,
};
use omnirt_manifest::{Capability, Manifest, Origin};
use wasmtime::{Engine, ExternType, InstancePre, Linker, Module, Store, Trap};

mod component;
mod sandbox;

use sandbox::{EpochTicker, MemoryLimiter};
pub use sandbox::{LimitExceeded, Limits, mib};

/// The function every app exports. omnirt calls it once per run.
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
        "the module imports `{module}.{name}`, which omnirt doesn't offer (see docs/application-format.md)"
    )]
    UnknownImport {
        /// The import module.
        module: String,
        /// The import name.
        name: String,
    },
    /// The module imports a host function with the wrong type.
    #[error("the module imports `omnirt.{name}` with the wrong type: it should be {expected}")]
    WrongImportType {
        /// The function.
        name: String,
        /// Its real signature.
        expected: String,
    },
    /// An imported host function or interface needs a capability the manifest didn't declare.
    #[error(
        "the app uses `{prefix}{name}`, which needs the `{capability}` capability: add `{request}` under [capabilities] in app.toml",
        prefix = if .name.starts_with("omnirt:") { "" } else { "omnirt." },
        request = capability.how_to_ask()
    )]
    MissingCapability {
        /// The core function name or fully qualified component interface.
        name: &'static str,
        /// The capability it needs.
        capability: Capability,
    },
    /// The module imports the data-point reader but the manifest declares no data points.
    #[error(
        "the module uses `omnirt.data_point_get` but asks for no data points: add a data point under [capabilities] in app.toml, for example `{example}` (supported: {supported})",
        example = Capability::PersonFullName.how_to_ask(),
        supported = Capability::data_point_names()
    )]
    MissingDataPoints,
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
    /// A host function or host resource failed.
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
    /// Who the run is for. The app can read it only through data points it was granted.
    /// Defaults to no person.
    pub context: ExecutionContext,
    /// Where log lines go. Defaults to standard output.
    pub log: LogSink,
    /// What tells the time to an app granted the clock. Defaults to the system clock.
    pub clock: Clock,
    /// Origins the host is willing to allow the app to contact, intersected with
    /// `capabilities.network` in `app.toml`. Defaults to empty.
    pub allowed_origins: BTreeSet<Origin>,
    /// Allow loopback connections (`127.0.0.0/8`, `::1`) and `http://` for loopback
    /// origins. Defaults to `false`.
    pub allow_local_network: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            allowed: BTreeSet::new(),
            storage: Storage::new(),
            context: ExecutionContext::default(),
            log: Arc::new(|line: &str| println!("{line}")),
            clock: Arc::new(SystemTime::now),
            allowed_origins: BTreeSet::new(),
            allow_local_network: false,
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
    /// The most memory the app had at once, in bytes.
    pub peak_memory_bytes: usize,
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
        if bundle.wasm().starts_with(b"\0asm\x0d\0\x01\0") {
            let pre = component::load(&self.engine, bundle.wasm(), &manifest)?;
            return Ok(App {
                engine: self.engine.clone(),
                _ticker: self.ticker.clone(),
                manifest,
                pre: Prepared::Component(pre),
            });
        }
        // `from_binary` refuses the text format, so only real binaries are run.
        let module = Module::from_binary(&self.engine, bundle.wasm())
            .map_err(|e| LoadError::InvalidModule(format!("{e:#}")))?;

        // Every import must be a host function with the right type and declaration.
        let mut uses_host = false;
        for import in module.imports() {
            let function = omnirt_host::function(import.name())
                .filter(|_| import.module() == omnirt_host::MODULE)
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
            if let Some(capability) = function.capability
                && !manifest.capabilities.contains(&capability)
            {
                return Err(LoadError::MissingCapability {
                    name: function.name,
                    capability,
                });
            }
            if function.name == "data_point_get"
                && !manifest.capabilities.iter().any(|cap| cap.is_data_point())
            {
                return Err(LoadError::MissingDataPoints);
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
        omnirt_host::add_to_linker(&mut linker, |data: &mut RunData| &mut data.host)
            .and_then(|()| linker.instantiate_pre(&module))
            .map(|pre| App {
                engine: self.engine.clone(),
                _ticker: self.ticker.clone(),
                manifest,
                pre: Prepared::Core(pre),
            })
            .map_err(|e| LoadError::InvalidModule(format!("{e:#}")))
    }
}

enum Prepared {
    Core(InstancePre<RunData>),
    Component(omnirt_host::component::GuestPre<RunData>),
}

/// A loaded app, ready to run any number of times.
pub struct App {
    engine: Engine,
    _ticker: Arc<EpochTicker>,
    manifest: Manifest,
    pre: Prepared,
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
        let max_storage_bytes = self.manifest.limits.storage_kb as usize * 1024;
        let storage = granted
            .allows(Capability::Storage)
            .then(|| {
                options
                    .storage
                    .for_app(&self.manifest.name, max_storage_bytes)
            })
            .transpose()
            .map_err(HostError::from)?;
        let limits = self.limits();
        let started = Instant::now();
        let deadline = started + limits.timeout;
        let network_policy = NetworkPolicy::new(
            &self.manifest.network_origins,
            &options.allowed_origins,
            options.allow_local_network,
        );
        let data = RunData {
            host: HostState::new(
                granted.clone(),
                storage,
                options.context,
                options.log,
                options.clock,
            )
            .with_network(network_policy, Some(deadline)),
            limiter: MemoryLimiter::new(limits.memory_bytes),
        };
        let mut store = Store::new(&self.engine, data);
        store.limiter(|data| &mut data.limiter);
        store
            .set_fuel(limits.fuel)
            .map_err(|e| classify(e, &limits))?;
        // The clock starts now.
        store.set_epoch_deadline(sandbox::deadline_ticks(limits.timeout));
        store.epoch_deadline_trap();

        match &self.pre {
            Prepared::Core(pre) => pre
                .instantiate(&mut store)
                .and_then(|instance| instance.get_typed_func::<(), ()>(&mut store, ENTRY_EXPORT))
                .and_then(|run| run.call(&mut store, ())),
            Prepared::Component(pre) => pre
                .instantiate(&mut store)
                .and_then(|instance| instance.call_run(&mut store)),
        }
        .map_err(|e| classify(e, &limits))?;

        Ok(RunReport {
            granted,
            fuel_used: limits.fuel - store.get_fuel().unwrap_or(0),
            elapsed: started.elapsed(),
            peak_memory_bytes: store.data().limiter.peak,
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
