//! The limits on one run.
//!
//! | Limit | How Wasmtime enforces it | What it measures |
//! | --- | --- | --- |
//! | memory | a [`ResourceLimiter`] ([`MemoryLimiter`]) | bytes of memory |
//! | fuel | [`Config::consume_fuel`] | roughly, WebAssembly instructions run, plus what host functions charge ([`omnirt_host::fuel`]) |
//! | time | [`Config::epoch_interruption`] and an [`EpochTicker`] | wall-clock time |
//!
//! Fuel and time are different on purpose. Fuel is the same on any machine, so it is the
//! fair way to limit work, but what a host function costs is set in advance, not timed, so
//! a slow disk or a long wait doesn't use more. The time limit counts those. Each covers
//! the other's blind spot.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use wasmtime::{Config, Engine, ResourceLimiter, Trap};

/// How often the [`EpochTicker`] ticks. Time limits are rounded up to whole ticks.
const EPOCH_TICK: Duration = Duration::from_millis(10);

/// The limits for one run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most memory, in bytes.
    pub memory_bytes: usize,
    /// The most fuel.
    pub fuel: u64,
    /// The most wall-clock time.
    pub timeout: Duration,
}

/// A limit that a run went over.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LimitExceeded {
    /// The app tried to grow its memory past the limit.
    #[error(
        "memory limit exceeded: the app asked for {:.1} MiB, the limit is {:.0} MiB",
        mib(*requested),
        mib(*limit)
    )]
    Memory {
        /// The bytes of memory the app asked for.
        requested: usize,
        /// The limit.
        limit: usize,
    },
    /// The app used up its fuel.
    #[error("fuel limit exceeded: the app used all {limit} units of fuel")]
    Fuel {
        /// The fuel the run started with.
        limit: u64,
    },
    /// The app ran out of time.
    #[error("time limit exceeded: the app ran for more than {limit_ms} ms")]
    Timeout {
        /// The limit, in milliseconds.
        limit_ms: u128,
    },
}

/// `bytes` in MiB, for messages.
pub fn mib(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// A Wasmtime engine that counts fuel and can interrupt runs that take too long.
pub(crate) fn engine() -> wasmtime::Result<Engine> {
    let mut config = Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(true);
    config.wasm_component_model(true);
    config.wasm_multi_memory(false);
    Engine::new(&config)
}

/// Stops an app that grows its memory past the limit. It stops the app instead of just
/// refusing to grow, so the host can say why the app stopped.
#[derive(Default)]
pub(crate) struct MemoryLimiter {
    pub(crate) pending: usize,
    pub(crate) limit: usize,
    /// The most memory the app has had, in bytes.
    pub(crate) peak: usize,
}

impl MemoryLimiter {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            ..Default::default()
        }
    }
}

impl ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        // Components may instantiate multiple single-memory modules in one store.
        let growth = desired.saturating_sub(current);
        // Linear memories only grow, so the aggregate is also the peak.
        let requested = self.peak.saturating_add(growth);
        if requested > self.limit {
            return Err(LimitExceeded::Memory {
                requested,
                limit: self.limit,
            }
            .into());
        }
        self.pending = growth;
        self.peak = requested;
        Ok(true)
    }

    fn memory_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        self.peak -= std::mem::take(&mut self.pending);
        Ok(())
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        // Tables hold function references; real apps need a few thousand at most.
        Ok(desired <= 100_000)
    }
}

/// The number of epoch ticks that covers `timeout`, plus one, because the next tick may
/// come at any moment.
pub(crate) fn deadline_ticks(timeout: Duration) -> u64 {
    let ticks = timeout.as_nanos().div_ceil(EPOCH_TICK.as_nanos()) + 1;
    u64::try_from(ticks).unwrap_or(u64::MAX)
}

/// Says which limit, if any, an error from Wasmtime means was hit.
pub(crate) fn limit_exceeded(error: &wasmtime::Error, limits: &Limits) -> Option<LimitExceeded> {
    if let Some(exceeded) = error.downcast_ref::<LimitExceeded>() {
        return Some(exceeded.clone());
    }
    match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => Some(LimitExceeded::Fuel { limit: limits.fuel }),
        Some(Trap::Interrupt) => Some(LimitExceeded::Timeout {
            limit_ms: limits.timeout.as_millis(),
        }),
        _ => None,
    }
}

/// Moves an engine's clock forward every [`EPOCH_TICK`] on a background thread, which is
/// what makes time limits fire. Stops when dropped.
pub(crate) struct EpochTicker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl EpochTicker {
    pub(crate) fn start(engine: &Engine) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("omnirt-epoch".into())
            .spawn({
                let stop = stop.clone();
                let engine = engine.clone();
                move || {
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(EPOCH_TICK);
                        engine.increment_epoch();
                    }
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
