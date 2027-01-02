//! What host functions cost in fuel.
//!
//! WebAssembly instructions use fuel, but the work a host function does for an app
//! doesn't unless the host charges for it. Each call pays a fixed cost plus a cost for
//! every byte it handles, so an app can't get much more done by asking the host to do it.
//!
//! The costs depend only on the call and on what the app has stored, never on the machine
//! or on where the storage is kept, so a run uses the same fuel everywhere.
//! `docs/application-format.md` lists them.

use wasmtime::{AsContextMut, Trap};

/// Any call.
pub const CALL: u64 = 500;
/// Each byte copied out of or into the app: keys, values, log text, data points,
/// input and output.
pub const COPIED_BYTE: u64 = 2;
/// `storage_set` and `storage_delete`, on top of [`CALL`]: they save to disk.
pub const STORAGE_CHANGE: u64 = 5_000_000;
/// Each byte of keys and values the app has stored when it calls `storage_set` or
/// `storage_delete`: they save all of it again.
pub const SAVED_BYTE: u64 = 40;

/// The cost of copying `bytes` bytes.
pub(crate) fn copying(bytes: usize) -> u64 {
    COPIED_BYTE * bytes as u64
}

/// The cost of a change to storage that already holds `stored` bytes.
pub(crate) fn changing_storage(stored: usize) -> u64 {
    STORAGE_CHANGE + SAVED_BYTE * stored as u64
}

/// Takes `cost` from the app's fuel. If there isn't enough left, takes all of it and stops
/// the app, as Wasmtime does when an instruction runs out.
pub(crate) fn charge(mut store: impl AsContextMut, cost: u64) -> wasmtime::Result<()> {
    let mut store = store.as_context_mut();
    let left = store.get_fuel()?.checked_sub(cost);
    store.set_fuel(left.unwrap_or(0))?;
    match left {
        Some(_) => Ok(()),
        None => Err(Trap::OutOfFuel.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasmtime::{Config, Engine, Store};

    #[test]
    fn a_charge_the_app_cannot_pay_takes_what_is_left() {
        let engine = Engine::new(Config::new().consume_fuel(true)).unwrap();
        let mut store = Store::new(&engine, ());
        store.set_fuel(10).unwrap();

        charge(&mut store, 4).unwrap();
        assert_eq!(store.get_fuel().unwrap(), 6);
        charge(&mut store, 6).unwrap();
        assert_eq!(store.get_fuel().unwrap(), 0);

        store.set_fuel(5).unwrap();
        let err = charge(&mut store, 6).unwrap_err();
        assert_eq!(err.downcast_ref::<Trap>(), Some(&Trap::OutOfFuel));
        assert_eq!(store.get_fuel().unwrap(), 0);
    }
}
