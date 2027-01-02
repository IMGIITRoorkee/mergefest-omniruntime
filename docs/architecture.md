# Architecture

## What happens when you run an app

```mermaid
flowchart TD
  A[app folder: app.toml + module] -->|omnirt build| B[.omni bundle]
  B -->|bundle: check the index, hashes and paths| C[Bundle]
  C -->|runtime: compile, check imports and exports| D[App]
  D -->|runtime: new instance with limits, grants and execution context| E[the app's run function]
  E -->|calls a host function| F[host: check the capability, check pointers]
  F --> G[log, input, output, storage, or a granted data point]
```

1. **Describe.** `manifest` reads `app.toml` and checks every value.
2. **Bundle.** `bundle` packs `app.toml` and the module into a tar file with a BLAKE3 hash of each file.
3. **Check.** Reading a bundle checks every file against its hash before anything is used. An app folder goes through the same checks.
4. **Load.** `runtime` compiles the module once. It must only import functions `host` offers, and must export `run`.
5. **Run.** Each run gets a new Wasmtime instance with its own memory, fuel and time limits, the capabilities it was granted, and its execution context: who the run is for.
6. **Call the host.** Functions in `host` check the capability first, then check every pointer the app passed.

## Crates

| Crate | Owns | Uses |
| --- | --- | --- |
| `manifest` | the `app.toml` format, and the list of capabilities | |
| `bundle` | the `.omni` format | manifest |
| `host` | the functions apps can call, permission checks, storage, the execution context | manifest, Wasmtime |
| `runtime` | loading and running apps, and their limits | manifest, bundle, host, Wasmtime |
| `cli` | the `omnirt` command, and reading test people (`--person`, `--as`) | all of them |
| `guest` | the app side of the host functions, for Rust apps | nothing |

Only `host` and `runtime` know about Wasmtime. `manifest` and `bundle` can be worked on without knowing anything about WebAssembly.

The end-to-end tests in `tests/` run with the `runtime` crate's tests.

## Decisions

**Two WebAssembly formats.** Core modules keep the `omnirt` host functions, which take `i32` numbers. The [Component Model prototype](component-model.md) uses generated bindings for the same host state. Its extra tooling is optional for app authors.

**No WASI.** WASI would give apps files, clocks, randomness and more, each of which needs a decision about how it's granted. Linking none of it keeps "what can an app do?" easy to answer.

**A fresh instance every run.** Runs share no memory, so one run can't leave anything behind for the next. The module is compiled once at load, so starting an instance is cheap.

**Both fuel and a time limit.** Fuel counts WebAssembly work plus a set cost for each call to a host function, and is the same on every machine. The time limit counts real time, so it also catches a host function that is slow on one machine. Each catches what the other misses.

**Per-app storage.** The host can keep storage in memory or on disk. `omnirt run` uses disk storage so apps can keep data between processes. Each app only gets a handle to its own storage.

**Built for Omniport.** OmniRuntime runs apps for one platform, Omniport, rather than trying to suit every platform. App names follow Omniport's rules, and data points about the person using an app have Omniport's names. Omniport isn't connected yet.

**Data points through one function.** Every data point is read through `data_point_get(name, ...)`, rather than a function per data point, so adding one needs no new host function. The capability it needs depends on the name, so it is checked when the function is called, not when the app is loaded. The app only ever gets the data points it was granted, never the whole person.

**The host says who the person is.** omnirt doesn't log anyone in or check identities. It trusts its host to say who a run is for, and makes sure the app only sees what was granted. `omnirt run --person` is for testing only.

## Errors

Library crates have their own error types made with `thiserror`, and the CLI prints them with `anyhow`. A host function that is misused stops the app with a typed error, which `runtime` turns back into a `RunError` so the caller can tell a limit from a crash from a refused permission.
