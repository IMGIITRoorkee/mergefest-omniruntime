# Changelog

## 0.1.0 (unreleased)

The first version: one app, end to end.

- `app.toml`, manifest version 1.
- Bundle format 1: a tar with a BLAKE3 hash of every file, checked before use.
- Runs WebAssembly modules on Wasmtime, in a fresh instance every run.
- Memory, fuel and time limits.
- The storage capability, granted by the host and checked in every storage function.
- Host functions `log`, `storage_get` and `storage_set`.
- In-memory key-value storage, separate for each app.
- `openrt new`, `build`, `run` and `verify`.
- `openrt-guest` for writing apps in Rust, and two examples.
