# Application format

An app contains an `app.toml`, a WebAssembly core module or component and optionally an `assets/` directory.
`omnirt build` packs them into a `.omni` bundle.

## Assets

Put templates, word lists and other files to include under `assets/`. The build packs
regular files at every depth, including hidden files. Missing `assets/` and empty
directories add no entries. The path `assets` must be a directory if present.

The build rejects symbolic links, Windows junctions and other special files at
`assets/` or anywhere inside it. Names must be UTF-8 and cannot contain `\` or
`:`. Entries keep their `assets/` prefix and use `/` between folders on every
platform. Each path must fit a USTAR header. Asset files count toward the 64 MiB
total for all files in the bundle.

## `app.toml`

```toml
manifest_version = 1

[app]
name = "simple_counter"
version = "0.1.0"
description = "Counts how many times it has run."

[build]
command = ["cargo", "build", "--target", "wasm32-unknown-unknown", "--release"]

[execution]
entry = "target/wasm32-unknown-unknown/release/simple_counter.wasm"

[limits]
memory_mb = 16
timeout_ms = 1000
fuel = 50_000_000

[capabilities]
storage = true
clock = false
data_points = []
```

| Field | Required | Allowed values | Default |
| --- | --- | --- | --- |
| `manifest_version` | yes | `1` | |
| `app.name` | yes | 1 to 64 lowercase letters, digits and underscores, starting with a letter, such as `mess_menu` (Omniport's rule for app names) | |
| `app.version` | yes | a version like `1.2.0` | |
| `app.description` | no | any text | |
| `build.command` | no | list of words: program and arguments run by `omnirt build` inside the app folder (never run by `omnirt run` or `omnirt verify`) | |
| `execution.entry` | yes | a path inside the app to a `.wasm` file, with `/` between folders | |
| `limits.memory_mb` | no | 1 to 4096 | 64 |
| `limits.timeout_ms` | no | 1 to 600000 | 3000 |
| `limits.fuel` | no | 1 or more | 1,000,000,000 |
| `limits.storage_kb` | no | 1 to 16384: the most the app may store, in KiB of keys and values together | 1024 |
| `capabilities.storage` | no | `true` or `false` | `false` |
| `capabilities.clock` | no | `true` or `false` | `false` |
| `capabilities.data_points` | no | data points by their Omniport names. Only `"person.full_name"` so far | `[]` |

Unknown keys are errors, so a typo is reported instead of ignored. The name is also the name of the app's storage.

## The entry point

`execution.entry` points to a binary WebAssembly core module or component.
For component imports, exports and a worked example, see [Running a WebAssembly component](component-model.md).

A core module must:

- export a function `run` that takes and returns nothing. omnirt calls it once per run.
- export its memory as `memory` if it imports any host function.
- import nothing but the host functions below. WASI isn't available.

Each run starts from a fresh instance: nothing in memory survives from one run to the next.

## Host functions for core modules

All come from the import module `omnirt`. Every parameter and result is an `i32`. Pointers and lengths point into the app's memory.

| Function | Capability | What it does |
| --- | --- | --- |
| `log(ptr, len)` | none | Writes one line of UTF-8 text. A run may log 1 MiB in all. |
| `storage_get(key_ptr, key_len, buf_ptr, buf_len) -> i32` | storage | Returns `-1` if the key isn't set. Otherwise returns the value's length, and copies the value into the buffer if it fits. If it doesn't fit, nothing is copied: grow the buffer and call again. |
| `storage_set(key_ptr, key_len, value_ptr, value_len) -> i32` | storage | Sets the key. Returns `0`, `-2` if the app would be storing more than `limits.storage_kb`, or `-3` if the key is empty or longer than 256 bytes. |
| `storage_delete(key_ptr, key_len) -> i32` | storage | Deletes a key in this app's storage. Returns `1` if it existed, `0` if it was missing, or `-3` if the key is empty or longer than 256 bytes. |
| `data_point_get(name_ptr, name_len, buf_ptr, buf_len) -> i32` | the data point named, such as `person.full_name` | Reads a data point about the person using the app. Returns `-1` if the run has no person or they have no value for it. Otherwise returns the value's length, and copies the UTF-8 value into the buffer if it fits, as `storage_get` does. |
| `clock_now() -> i32` | clock | Returns the current time in whole seconds since 1970-01-01 00:00 UTC. Read the result as unsigned: it lasts until 2106. Every call in one run returns the same time. |
| `input_get(buf_ptr, buf_len) -> i32` | none | Reads the input this run was given. Returns `-1` if there isn't one. Otherwise returns its length, and copies it into the buffer if it fits, as `storage_get` does. |
| `output_set(ptr, len) -> i32` | none | Sets the output this run hands back, replacing any set before. Returns `0`, or `-2` if it's over 1 MiB, in which case the output set before stays. |

These stop the app instead of returning a code: a pointer outside its memory, log text that isn't UTF-8, logging too much, calling a function without the capability it needs, or asking `data_point_get` for a data point omnirt doesn't support. See [capability-system.md](capability-system.md).

### What each call costs in fuel

Host functions use up the app's `limits.fuel` too, in core modules and components alike. A call that costs more than what's left stops the app with the usual fuel error and does nothing.

| Work | Fuel |
| --- | --- |
| Any call | 500 |
| Each byte copied: keys, values, log text, data point names and values, input and output | 2 |
| `storage_set` or `storage_delete`, on top of the above | 5,000,000 |
| Each byte of keys and values the app has stored when it calls `storage_set` or `storage_delete` | 40 |

For example, `storage_set` with a 4-byte key and a 1-byte value costs 5,000,510 in an app that has stored nothing yet, and about 47 million once it has stored 1 MiB. Changing storage costs this much because every change saves everything the app has stored to disk again. With the default fuel, an app can change a small amount of storage about 200 times in one run, so keep related values under one key and save once at the end. An app that stores close to the 16 MiB maximum pays about 676 million for each change, so it may need a higher `limits.fuel`.

The costs were chosen so that an app with the default limits runs out of fuel before it runs out of time. They are the same whether the storage is in memory or on disk, and whether or not a call changes anything: a missing key or a full quota doesn't make it cheaper. `storage_get` and `data_point_get` pay for the whole value even if it doesn't fit the buffer. `input_get` pays for the input only when it fits, and `output_set` doesn't pay for the bytes of an output over the limit, as neither is copied.

In Rust, [`omnirt-guest`](../crates/guest) wraps all of this. `omnirt_guest::storage::delete(key)` returns `Ok(true)` for a deletion, `Ok(false)` for a missing key and `Err(StorageError::InvalidKey)` for an invalid key. Deleting a key frees the space used by both the key and its value. A subsequent `storage_get` returns `-1` until the key is set again.

### Input and output

A run can be given one input and can hand back one output. Both are plain bytes: text, JSON, an image, or anything else the app and its host agree on. Each can be up to 1 MiB.

- **An input over the limit** is refused before the app starts. The app never sees part of it.
- **An output over the limit** gets `-2`, and the app keeps running. It can set a smaller one.
- **An empty input** has length `0`. That's different from no input, which is `-1`.
- **Only a run that finishes hands back its output.** If the app crashes or goes over a limit, the output is dropped.

Neither needs a capability. The input is what the host chose to give this run, and the output goes back to that host and nowhere else, so an app can't use them to reach anything it wasn't handed. The host shouldn't trust the output, as it can be any bytes.

In Rust, that's `omnirt_guest::input()` and `omnirt_guest::set_output(bytes)`:

```rust
if let Some(bytes) = omnirt_guest::input() {
    let text = String::from_utf8_lossy(&bytes).to_uppercase();
    let _ = omnirt_guest::set_output(text.as_bytes());
}
```

`omnirt run --input FILE` gives the app a file, and `--input -` gives it standard input. The output is printed after the run. A program that uses OmniRuntime as a library sets `RunOptions::input` and reads `RunReport::output`. [`examples/uppercase`](../examples/uppercase) is a whole app.

## Bundles (formats 1 and 2)

A `.omni` file packs the app's files in a deterministic tar archive:

- **Format 1** (default in `omnirt build`): an uncompressed tar archive. List it with `tar tvf app.omni`.
- **Format 2** (`omnirt build --format 2`): the same deterministic tar archive compressed as a single-threaded zstd stream at level 3 (magic bytes `28 B5 2F FD`). List it with:

  ```sh
  zstd -dc app.omni | tar -tvf -
  ```

```text
simple_counter-0.1.0.omni
├── omnirt-bundle.json
├── omnirt-signature.json   (optional)
├── app.toml
└── target/wasm32-unknown-unknown/release/simple_counter.wasm
```

The first file is always `omnirt-bundle.json`, the index:

```json
{"format":1,"files":[{"path":"app.toml","size":291,"blake3":"5d1c…"},{"path":"target/…/simple_counter.wasm","size":20811,"blake3":"a07e…"}]}
```

Format 2 writes `"format": 2` in its archive index. It lists every other file, in path order, with its uncompressed size and the BLAKE3 hash of its contents. Every tar header is written the same way (mode `0644`, owner `0`, mtime `0`), and format 2 fixes zstd compression to level 3, single-threaded, with the encoder version pinned in `Cargo.lock`, so the same app always gives the same bytes.

The bundle's **digest** is always the BLAKE3 hash of the canonical format 1 index JSON (`"format": 1` with the path-sorted `path`, uncompressed `size`, and `blake3` entries). Because the index holds every file's hash, changing any byte of any file changes the digest, while changing the bundle format or zstd compression level keeps the digest identical.

`omnirt verify` prints the detected format (`Format 1` or `Format 2`) for `.omni` files (and `"format": 1` or `2` with `--json`; `null` for app folders). `omnirt sign` preserves the input bundle's format.

To defend against zip bombs and malformed archives, `omnirt` detects format 2 from the first 4 bytes and enforces these limits before anything in the bundle is used:

- the container format must match `omnirt-bundle.json`'s `format` field (format 1 requires an uncompressed tar; format 2 requires a zstd stream);
- the zstd decoder memory window is capped at 64 MiB (`window_log_max = 26`);
- the decompressed stream is read through a bounded reader whose initial limit covers `omnirt-bundle.json` and, once the index is parsed, is raised to cover the index, an optional signature, the declared file sizes, up to 1 KiB of tar header/padding overhead per listed file, and tar end-of-archive blocks;
- `omnirt-bundle.json` is capped at 4 MiB, `omnirt-signature.json` at 16 KiB, and declared file sizes are checked for overflow, duplicate paths, and the 64 MiB total before unpacking any files.

A bundle is also refused if the index isn't first or can't be read, a file isn't in the index or is missing from the bundle, a hash doesn't match, the signature is invalid, a path leaves the bundle (`..`, `/` at the start, `\`), a path is both a file and a folder (`assets/menu` and `assets/menu/sunday.txt`), an entry isn't a regular file, the files add up to more than 64 MiB, or `app.toml` is invalid. Unpacking never overwrites existing files.

## Signing bundles

A bundle may carry an Ed25519 signature in `omnirt-signature.json`, placed right after `omnirt-bundle.json`:

```json
{"algorithm":"ed25519","public_key":"<64 lowercase hex chars>","signature":"<128 lowercase hex chars>"}
```

The signature is computed over the 59-byte domain-separated message `"omnirt-bundle-signature-v1\0" || digest`, where `digest` is the 32 raw bytes of the bundle's BLAKE3 digest. Because `omnirt-signature.json` is not listed in `omnirt-bundle.json`, signing a bundle does not change its digest.

`omnirt keygen --output <FILE>` creates a private key (`ed25519-secret:<hex>`) and matching public key (`ed25519:<hex>`). `omnirt sign` attaches a signature to a `.omni` bundle. `omnirt verify` and `omnirt run` always reject a corrupted or mismatched signature; pass `--trusted-key <KEY_OR_FILE>` (repeatable) to require a signature from a known key.
