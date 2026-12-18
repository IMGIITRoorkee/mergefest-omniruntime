# Application format

An app is an `app.toml` and a WebAssembly module. `openrt build` packs them into a `.ort` bundle.

## `app.toml`

```toml
manifest_version = 1

[app]
name = "simple-counter"
version = "0.1.0"
description = "Counts how many times it has run."

[execution]
entry = "target/wasm32-unknown-unknown/release/simple_counter.wasm"

[limits]
memory_mb = 16
timeout_ms = 1000
fuel = 50_000_000

[capabilities]
storage = true
```

| Field | Required | Allowed values | Default |
| --- | --- | --- | --- |
| `manifest_version` | yes | `1` | |
| `app.name` | yes | 1 to 64 lowercase letters, digits and hyphens, starting with a letter | |
| `app.version` | yes | a version like `1.2.0` | |
| `app.description` | no | any text | |
| `execution.entry` | yes | a path inside the app to a `.wasm` file, with `/` between folders | |
| `limits.memory_mb` | no | 1 to 4096 | 64 |
| `limits.timeout_ms` | no | 1 to 600000 | 3000 |
| `limits.fuel` | no | 1 or more | 1,000,000,000 |
| `capabilities.storage` | no | `true` or `false` | `false` |

Unknown keys are errors, so a typo is reported instead of ignored. The name is also the name of the app's storage.

## The module

The entry must be a binary WebAssembly module, not the text format. It must:

- export a function `run` that takes and returns nothing. openrt calls it once per run.
- export its memory as `memory` if it imports any host function.
- import nothing but the host functions below. WASI isn't available.

Each run starts from a fresh instance: nothing in memory survives from one run to the next.

## Host functions

All come from the import module `openrt`. Every parameter and result is an `i32`. Pointers and lengths point into the app's memory.

| Function | Capability | What it does |
| --- | --- | --- |
| `log(ptr, len)` | none | Writes one line of UTF-8 text. A run may log 1 MiB in all. |
| `storage_get(key_ptr, key_len, buf_ptr, buf_len) -> i32` | storage | Returns `-1` if the key isn't set. Otherwise returns the value's length, and copies the value into the buffer if it fits. If it doesn't fit, nothing is copied: grow the buffer and call again. |
| `storage_set(key_ptr, key_len, value_ptr, value_len) -> i32` | storage | Sets the key. Returns `0`, `-2` if the app would be storing more than 1 MiB, or `-3` if the key is empty or longer than 256 bytes. |

These stop the app instead of returning a code: a pointer outside its memory, log text that isn't UTF-8, logging too much, or calling a storage function without the storage capability.

In Rust, [`openrt-guest`](../crates/guest) wraps all of this.

## Bundles (format 1)

A `.ort` file is a tar archive. You can list one with `tar tvf app.ort`.

```text
simple-counter-0.1.0.ort
├── openrt-bundle.json
├── app.toml
└── target/wasm32-unknown-unknown/release/simple_counter.wasm
```

The first file is always `openrt-bundle.json`, the index:

```json
{"format":1,"files":[{"path":"app.toml","size":291,"blake3":"5d1c…"},{"path":"target/…/simple_counter.wasm","size":20811,"blake3":"a07e…"}]}
```

It lists every other file, in order, with its size and the BLAKE3 hash of its contents. Every tar header is written the same way, so the same app always gives the same bytes.

The bundle's **digest** is the BLAKE3 hash of the index. Because the index holds every file's hash, changing any byte of any file changes the digest.

A bundle is refused, before anything in it is used, if the index isn't first or can't be read, a file isn't in the index or is missing from the bundle, a hash doesn't match, a path leaves the bundle (`..`, `/` at the start, `\`), an entry isn't a regular file, the files add up to more than 64 MiB, or `app.toml` is invalid. Unpacking never overwrites existing files.
