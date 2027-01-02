# Changelog

## Unreleased

- Apps with the `storage` capability can now delete keys with `omnirt.storage_delete` or the Rust wrapper `omnirt_guest::storage::delete`.
- `limits.storage_kb` in `app.toml` sets how much an app may store, from 1 KiB to 16 MiB. The default is still 1 MiB.
- Components can now delete storage keys, and read the time if they have the `clock` capability.
- Calls to host functions use up fuel: a fixed cost, plus a cost for each byte. Saving to storage costs the most, about 5 million each time.
- `omnirt new` pins `omnirt-guest` to the release that matches the installed `omnirt`, so new apps no longer follow the default branch.
- A run can be given an input and hand back an output, up to 1 MiB each: `input_get` and `output_set`, `omnirt_guest::input` and `set_output`, the component interface `omnirt:app/io`, `RunOptions::input` and `RunReport::output`, and `omnirt run --input FILE`.
- A bundle that uses the same path as a file and as a folder, such as `assets/menu` and `assets/menu/sunday.txt`, is now refused when it's read. Before, it was accepted but couldn't be unpacked.
- The `app.toml` and bundle readers now have fuzz targets, in `fuzz/`.

## 0.1.0 (2026-12-20), early preview

The first version: one app, end to end.

- `app.toml`, manifest version 1.
- Bundle format 1: a tar with a BLAKE3 hash of every file, checked before use.
- Runs WebAssembly modules on Wasmtime, in a fresh instance every run.
- Memory, fuel and time limits.
- The storage capability, granted by the host and checked in every storage function.
- Host functions `log`, `storage_get`, `storage_set` and `data_point_get`.
- In-memory key-value storage, separate for each app.
- `omnirt new`, `build`, `run` and `verify`.
- App names follow Omniport's rule: lowercase letters, digits and underscores.
- The execution context: who a run is for. `omnirt run --person FILE` and `--as student` supply a test person.
- Data points, named as Omniport names them: `data_points = ["person.full_name"]` in `app.toml`, granted with `--grant person.full_name`, read with the host function `data_point_get`.
- `omnirt-guest` for writing apps in Rust, and three examples.
