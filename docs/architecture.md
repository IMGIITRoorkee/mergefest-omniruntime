# Architecture

## What happens when you run an app

```mermaid
flowchart TD
  A[app folder: app.toml + module] -->|openrt build| B[.ort bundle]
  B -->|bundle: check the index, hashes and paths| C[Bundle]
  C -->|runtime: compile, check imports and exports| D[App]
  D -->|runtime: new instance with limits and grants| E[the app's run function]
  E -->|calls a host function| F[host: check the capability, check pointers]
  F --> G[log or storage]
```

1. **Describe.** `manifest` reads `app.toml` and checks every value.
2. **Bundle.** `bundle` packs `app.toml` and the module into a tar file with a BLAKE3 hash of each file.
3. **Check.** Reading a bundle checks every file against its hash before anything is used. An app folder goes through the same checks.
4. **Load.** `runtime` compiles the module once. It must only import functions `host` offers, and must export `run`.
5. **Run.** Each run gets a new Wasmtime instance with its own memory, fuel and time limits, and the capabilities it was granted.
6. **Call the host.** Functions in `host` check the capability first, then check every pointer the app passed.

## Crates

| Crate | Owns | Uses |
| --- | --- | --- |
| `manifest` | the `app.toml` format, and the list of capabilities | |
| `bundle` | the `.ort` format | manifest |
| `host` | the functions apps can call, permission checks, storage | manifest, Wasmtime |
| `runtime` | loading and running apps, and their limits | manifest, bundle, host, Wasmtime |
| `cli` | the `openrt` command | all of them |
| `guest` | the app side of the host functions, for Rust apps | nothing |

Only `host` and `runtime` know about Wasmtime. `manifest` and `bundle` can be worked on without knowing anything about WebAssembly.

The end-to-end tests in `tests/` run with the `runtime` crate's tests.

## Decisions

**Plain modules and four-number functions, not the Component Model.** Wasmtime can also run *components*, which pass strings and lists between app and host and generate bindings from an interface file (WIT). That is where WebAssembly is heading, but it needs extra tools to build apps and hides the boundary behind generated code. OpenRuntime uses plain modules: three host functions that take `i32` numbers, each a few lines in `crates/host`, easy to read and check. Apps build with nothing but `cargo`. Moving to components would need a proposal first; see the roadmap.

**No WASI.** WASI would give apps files, clocks, randomness and more, each of which needs a decision about how it's granted. Linking none of it keeps "what can an app do?" easy to answer.

**A fresh instance every run.** Runs share no memory, so one run can't leave anything behind for the next. The module is compiled once at load, so starting an instance is cheap.

**Both fuel and a time limit.** Fuel counts WebAssembly work and is the same on every machine. The time limit counts real time, including time inside host functions. Each catches what the other misses.

**Storage in memory.** Storage is kept in memory, which is enough to show apps keeping data between runs without one app seeing another's. Saving it to disk is an open issue.

## Errors

Library crates have their own error types made with `thiserror`, and the CLI prints them with `anyhow`. A host function that is misused stops the app with a typed error, which `runtime` turns back into a `RunError` so the caller can tell a limit from a crash from a refused permission.
