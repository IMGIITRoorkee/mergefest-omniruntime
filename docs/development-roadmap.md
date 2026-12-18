# Development roadmap

OpenRuntime is building v0.1: a small runtime that takes an app from source to a safe, limited run. This page lists what's done and what's still open. Most open items are an issue you can pick up.

## Done

- [x] `app.toml`, checked
- [x] Bundles with a BLAKE3 hash of every file
- [x] Running apps with Wasmtime, a fresh instance every run
- [x] Memory, fuel and time limits
- [x] Capabilities granted by the host and checked at every call
- [x] Storage in memory, separate for each app
- [x] `openrt new`, `build`, `run`, `verify`

## Easier to use

- More helpful CLI messages and commands, such as `openrt extract`
- Passing input to an app and getting output back
- Checking at load that an app only uses capabilities it asks for
- More examples, including one in another language
- More tests, including fuzzing the manifest and bundle readers

## Storage

- Saving storage to disk
- Storage quotas set in `app.toml`
- Deleting keys

## Capabilities

- Network access, limited to hosts the person running the app allows
- Reading an app's own files
- A clock

## Trust

- Signed bundles (Ed25519)
- Apps known by who signed them, not just their name

## Bigger ideas

These need a proposal before any code:

- Moving the host functions to WIT and the Component Model
- An HTTP server that runs an app per request

## Not planned

- Running anything other than WebAssembly
- Hosting, accounts or billing: those belong to whoever uses OpenRuntime
