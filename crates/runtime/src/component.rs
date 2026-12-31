use super::{Capability, Engine, LoadError, Manifest, RunData};
use omnirt_host::component::{Guest, GuestPre};
use wasmtime::component::{Component, HasSelf, Linker};

pub(super) fn load(
    engine: &Engine,
    bytes: &[u8],
    manifest: &Manifest,
) -> Result<GuestPre<RunData>, LoadError> {
    let invalid = |err: wasmtime::Error| LoadError::InvalidModule(format!("{err:#}"));
    let component = Component::from_binary(engine, bytes).map_err(invalid)?;
    for (name, _) in component.component_type().imports(engine) {
        match name {
            "omnirt:app/logging@0.1.0" | "omnirt:app/io@0.1.0" => {}
            "omnirt:app/storage@0.1.0" => {
                if !manifest.capabilities.contains(&Capability::Storage) {
                    return Err(LoadError::MissingCapability {
                        name: "omnirt:app/storage",
                        capability: Capability::Storage,
                    });
                }
            }
            "omnirt:app/clock@0.1.0" => {
                if !manifest.capabilities.contains(&Capability::Clock) {
                    return Err(LoadError::MissingCapability {
                        name: "omnirt:app/clock",
                        capability: Capability::Clock,
                    });
                }
            }
            "omnirt:app/data-points@0.1.0" => {
                if !manifest.capabilities.iter().any(|c| c.is_data_point()) {
                    return Err(LoadError::MissingDataPoints);
                }
            }
            _ => {
                return Err(LoadError::UnknownImport {
                    module: "component".into(),
                    name: name.to_owned(),
                });
            }
        }
    }
    let mut linker = Linker::<RunData>::new(engine);
    Guest::add_to_linker::<_, HasSelf<_>>(&mut linker, |data| &mut data.host).map_err(invalid)?;
    let pre = linker.instantiate_pre(&component).map_err(invalid)?;
    GuestPre::new(pre).map_err(invalid)
}
