//! Synchronous component bindings for the same host state used by core modules.
use super::{HostError, HostState, MAX_OUTPUT_BYTES, StorageError, fuel, storage as app_storage};
use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

wasmtime::component::bindgen!({
    path: "../../wit",
    world: "guest",
    imports: { default: trappable },
});

use omnirt::app::{clock, data_points, io, logging, storage};

/// Adds every interface to `linker`. `get` finds the [`HostState`] in the store.
///
/// The generated `Guest::add_to_linker` gives a function only the [`HostState`]. Charging
/// fuel needs the store, so each function is added here instead. The capability check
/// still comes first. An argument has been copied out of the app by the time it's charged
/// for, so an app that can't pay gets at most that one copy.
pub fn add_to_linker<T: 'static>(
    linker: &mut Linker<T>,
    get: fn(&mut T) -> &mut HostState,
) -> wasmtime::Result<()> {
    linker.instance("omnirt:app/logging@0.1.0")?.func_wrap(
        "log",
        move |mut store: StoreContextMut<'_, T>, (message,): (String,)| {
            fuel::charge(&mut store, fuel::CALL + fuel::copying(message.len()))?;
            logging::Host::log(get(store.data_mut()), message)
        },
    )?;

    let mut storage = linker.instance("omnirt:app/storage@0.1.0")?;
    storage.func_wrap(
        "get",
        move |mut store: StoreContextMut<'_, T>, (key,): (Vec<u8>,)| {
            app_storage(get(store.data_mut()), "omnirt.storage_get")?;
            fuel::charge(&mut store, fuel::CALL + fuel::copying(key.len()))?;
            let value = storage::Host::get(get(store.data_mut()), key)?;
            let len = value.as_ref().map_or(0, Vec::len);
            fuel::charge(&mut store, fuel::copying(len))?;
            Ok((value,))
        },
    )?;
    storage.func_wrap(
        "set",
        move |mut store: StoreContextMut<'_, T>, (key, value): (Vec<u8>, Vec<u8>)| {
            let app = app_storage(get(store.data_mut()), "omnirt.storage_set")?;
            let copied = fuel::copying(key.len()) + fuel::copying(value.len());
            let change = fuel::changing_storage(app.used_bytes());
            fuel::charge(&mut store, fuel::CALL + copied + change)?;
            Ok((storage::Host::set(get(store.data_mut()), key, value)?,))
        },
    )?;
    storage.func_wrap(
        "delete",
        move |mut store: StoreContextMut<'_, T>, (key,): (Vec<u8>,)| {
            let app = app_storage(get(store.data_mut()), "omnirt.storage_delete")?;
            let change = fuel::changing_storage(app.used_bytes());
            fuel::charge(&mut store, fuel::CALL + fuel::copying(key.len()) + change)?;
            Ok((storage::Host::delete(get(store.data_mut()), key)?,))
        },
    )?;

    linker.instance("omnirt:app/clock@0.1.0")?.func_wrap(
        "now",
        move |mut store: StoreContextMut<'_, T>, (): ()| {
            let seconds = clock::Host::now(get(store.data_mut()))?;
            fuel::charge(&mut store, fuel::CALL)?;
            Ok((seconds,))
        },
    )?;

    linker.instance("omnirt:app/data-points@0.1.0")?.func_wrap(
        "get",
        move |mut store: StoreContextMut<'_, T>, (name,): (String,)| {
            fuel::charge(&mut store, fuel::CALL + fuel::copying(name.len()))?;
            let value = data_points::Host::get(get(store.data_mut()), name)?;
            let len = value.as_ref().map_or(0, String::len);
            fuel::charge(&mut store, fuel::copying(len))?;
            Ok((value,))
        },
    )?;

    let mut io = linker.instance("omnirt:app/io@0.1.0")?;
    io.func_wrap("input", move |mut store: StoreContextMut<'_, T>, (): ()| {
        let len = get(store.data_mut()).input.as_ref().map_or(0, |i| i.len());
        fuel::charge(&mut store, fuel::CALL + fuel::copying(len))?;
        Ok((io::Host::input(get(store.data_mut()))?,))
    })?;
    io.func_wrap(
        "set-output",
        move |mut store: StoreContextMut<'_, T>, (output,): (Vec<u8>,)| {
            fuel::charge(&mut store, fuel::CALL + fuel::copying(output.len()))?;
            Ok((io::Host::set_output(get(store.data_mut()), output)?,))
        },
    )
}

impl logging::Host for HostState {
    fn log(&mut self, message: String) -> wasmtime::Result<()> {
        self.log_line(&message)
    }
}

impl storage::Host for HostState {
    fn get(&mut self, key: Vec<u8>) -> wasmtime::Result<Option<Vec<u8>>> {
        Ok(app_storage(self, "omnirt.storage_get")?.get(&key))
    }

    fn set(
        &mut self,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> wasmtime::Result<Result<(), storage::StorageError>> {
        storage_result(app_storage(self, "omnirt.storage_set")?.set(&key, &value))
    }

    fn delete(&mut self, key: Vec<u8>) -> wasmtime::Result<Result<bool, storage::StorageError>> {
        storage_result(app_storage(self, "omnirt.storage_delete")?.delete(&key))
    }
}

/// The component handles a bad key or a full quota itself. Any other error stops it.
fn storage_result<T>(
    result: Result<T, StorageError>,
) -> wasmtime::Result<Result<T, storage::StorageError>> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(StorageError::InvalidKey) => Ok(Err(storage::StorageError::InvalidKey)),
        Err(StorageError::QuotaExceeded) => Ok(Err(storage::StorageError::QuotaExceeded)),
        Err(err) => Err(HostError::Storage(err).into()),
    }
}

impl clock::Host for HostState {
    fn now(&mut self) -> wasmtime::Result<u64> {
        self.read_clock()
    }
}

impl data_points::Host for HostState {
    fn get(&mut self, name: String) -> wasmtime::Result<Option<String>> {
        self.read_data_point(&name)
    }
}

impl io::Host for HostState {
    fn input(&mut self) -> wasmtime::Result<Option<Vec<u8>>> {
        Ok(self.input.as_ref().map(|input| input.to_vec()))
    }

    fn set_output(&mut self, output: Vec<u8>) -> wasmtime::Result<Result<(), io::OutputError>> {
        if output.len() > MAX_OUTPUT_BYTES {
            return Ok(Err(io::OutputError::TooLarge));
        }
        self.output = Some(output);
        Ok(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CapabilityDenied, Grants, MAX_LOG_BYTES, Storage};
    use omnirt_manifest::Capability;
    use std::sync::Arc;

    #[test]
    fn component_calls_share_grants_and_quotas() {
        let requested = [Capability::Storage, Capability::PersonFullName].into();
        let mut host = HostState::new(
            Grants::new(&requested, &Default::default()),
            Some(Storage::new().for_app("sample", 1024).unwrap()),
            Default::default(),
            Arc::new(|_| {}),
            Arc::new(std::time::SystemTime::now),
        );
        assert!(
            storage::Host::get(&mut host, vec![1])
                .unwrap_err()
                .is::<CapabilityDenied>()
        );
        assert!(
            data_points::Host::get(&mut host, "person.full_name".into())
                .unwrap_err()
                .is::<CapabilityDenied>()
        );
        host.grants = Grants::new(&requested, &requested);
        assert_eq!(
            data_points::Host::get(&mut host, "person.full_name".into()).unwrap(),
            None
        );
        assert!(matches!(
            storage::Host::set(&mut host, vec![], vec![]).unwrap(),
            Err(storage::StorageError::InvalidKey)
        ));
        assert!(matches!(
            storage::Host::set(&mut host, vec![1], vec![0; 1024]).unwrap(),
            Err(storage::StorageError::QuotaExceeded)
        ));
        storage::Host::set(&mut host, vec![255], vec![0, 255])
            .unwrap()
            .unwrap();
        assert_eq!(
            storage::Host::get(&mut host, vec![255]).unwrap(),
            Some(vec![0, 255])
        );
        assert!(matches!(
            storage::Host::delete(&mut host, vec![]).unwrap(),
            Err(storage::StorageError::InvalidKey)
        ));
        assert!(
            storage::Host::delete(&mut host, vec![255])
                .unwrap()
                .unwrap()
        );
        logging::Host::log(&mut host, "a".repeat(MAX_LOG_BYTES)).unwrap();
        assert!(matches!(
            logging::Host::log(&mut host, "b".into())
                .unwrap_err()
                .downcast_ref::<HostError>(),
            Some(HostError::LogLimit)
        ));
    }

    #[test]
    fn component_reports_disk_write_failure_as_host_error() {
        let dir = tempfile::tempdir().unwrap();
        let app = Storage::on_disk(dir.path())
            .for_app("sample", 1024)
            .unwrap();
        // A directory at the snapshot path makes replacement fail.
        std::fs::create_dir(dir.path().join("sample/shared/storage.json")).unwrap();
        let requested = [Capability::Storage].into();
        let mut host = HostState::new(
            Grants::new(&requested, &requested),
            Some(app),
            Default::default(),
            Arc::new(|_| {}),
            Arc::new(std::time::SystemTime::now),
        );

        let err = storage::Host::set(&mut host, vec![1], vec![2]).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<HostError>(),
            Some(HostError::Storage(StorageError::Disk(_)))
        ));
        assert_eq!(storage::Host::get(&mut host, vec![1]).unwrap(), None);
    }
}
