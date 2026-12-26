# Troubleshooting

Common errors from `omnirt`, why they happen, and how to fix them. See
[getting-started.md](getting-started.md#exit-codes) for exit codes.

> **Note:** Operating-system error messages come from your platform and can differ
> across systems. For example, Windows reports
> `The system cannot find the file specified. (os error 2)`, while Linux and
> macOS report `No such file or directory (os error 2)`.

## `omnirt new`

### Invalid app name

```text
error: `Bad-Name` is not a valid app name: use 1 to 64 lowercase letters, digits and underscores, starting with a letter, such as `mess_menu`
```

**Why it happens:** App names are used as folder names, Rust crate names, and bundle filenames, so uppercase letters, hyphens, spaces, and leading digits are rejected.

**How to fix it:** Pass a lowercase name starting with a letter, using only `a`–`z`, `0`–`9`, and `_` (for example, `omnirt new mess_menu`).

### Target folder already exists

```text
error: demo_app already exists
```

**Why it happens:** `omnirt new <name>` refuses to overwrite an existing directory or file with the same name.

**How to fix it:** Choose a different app name or remove/rename the existing folder before running `omnirt new` again.

---

## `omnirt build`

### Path is not a folder

```text
error: not_a_dir.txt is not an app folder
```

**Why it happens:** `omnirt build` expects a directory containing `app.toml`, not a regular file or `.omni` bundle.

**How to fix it:** Pass the path to your app directory (or run `omnirt build` with no arguments from inside the app folder).

### Missing `app.toml`

```text
error: couldn't read the app in empty_dir: couldn't read empty_dir\app.toml: The system cannot find the file specified. (os error 2): The system cannot find the file specified. (os error 2)
```

**Why it happens:** The folder passed to `omnirt build` does not contain an `app.toml` manifest.

**How to fix it:** Run `omnirt build` inside an app folder created by `omnirt new`, or create an `app.toml` manifest in that folder first (see [application-format.md](application-format.md)).

### Invalid TOML syntax or unknown fields in `app.toml`

```text
error: couldn't read the app in bad_toml: app.toml is not in the expected format: TOML parse error at line 1, column 5
  |
1 | not valid = [toml
  |     ^
key with no value, expected `=`
```

```text
error: couldn't read the app in bad_manifest: app.toml is not in the expected format: TOML parse error at line 4, column 1
  |
4 | entry = "app.wasm"
  | ^^^^^
unknown field `entry`, expected one of `name`, `version`, `description`
```

**Why it happens:** `app.toml` has a syntax error, a value of the wrong type, or a field placed under the wrong table (for example, putting `entry` under `[app]` instead of `[execution]`).

**How to fix it:** Fix the TOML syntax at the reported line and column, and ensure each setting is under its expected table (`[app]`, `[build]`, `[execution]`, `[limits]`, or `[capabilities]`).

### Invalid manifest values (`app.name`, `app.version`, etc.)

```text
error: couldn't read the app in bad_manifest: app.toml has 2 problems:
  - `app.name`: `Bad-Name` is not a valid app name: use 1 to 64 lowercase letters, digits and underscores, starting with a letter, such as `mess_menu`
  - `app.version`: `not-semver` is not a version like `0.1.0`: unexpected character 'n' while parsing major version number
```

**Why it happens:** `app.toml` parsed as valid TOML, but one or more fields broke validation rules (such as an invalid app name, a non-semver version, or a zero limit).

**How to fix it:** Update each listed field in `app.toml` according to the message (for example, lowercase `app.name` and `MAJOR.MINOR.PATCH` `app.version`).

### Unsupported data point in `app.toml`

```text
error: couldn't read the app in bad_dp: app.toml has 1 problem:
  - `capabilities.data_points`: has `person.unknown_field`, which is not a data point omnirt supports (supported: person.full_name)
```

**Why it happens:** `[capabilities] data_points` in `app.toml` lists a data point name that `omnirt` does not recognize.

**How to fix it:** Replace or remove the unsupported name so `data_points` only contains supported values (such as `data_points = ["person.full_name"]`).

### Build tool not found

```text
error: couldn't find `nonexistent_build_tool_xyz` to run the build command: make sure it is installed and on your PATH, or skip it with --no-build
```

**Why it happens:** The executable in `[build] command` in `app.toml` is not installed or not on your `PATH`.

**How to fix it:** Install the build tool (such as `cargo` with the `wasm32-unknown-unknown` target) and add it to your `PATH`, or pass `--no-build` if your `.wasm` binary is already compiled.

### Build command exited with a non-zero status

```text
error: build command `cmd /c exit 1` failed with exit code 1; fix the build error above or skip it with --no-build
```

**Why it happens:** The command configured under `[build] command` ran, printed compiler or build errors to stderr, and returned a non-zero exit code.

**How to fix it:** Fix the compiler or build errors printed above the message, or pass `--no-build` to bundle existing files without running the build step.

### Missing entry `.wasm` file

```text
error: couldn't read the app in no_entry: app.toml names `missing.wasm` as the entry, but it's not in the app
```

**Why it happens:** The file path set in `[execution] entry` does not exist inside the app directory (for example, when using `--no-build` before compiling the WebAssembly module).

**How to fix it:** Build the `.wasm` binary first or update `[execution] entry` in `app.toml` to point to the actual compiled `.wasm` path relative to the app folder.

### Invalid WebAssembly binary

```text
error: the app can't be loaded: the entry is not a valid WebAssembly module: failed to parse WebAssembly module: magic header not detected: bad magic number - expected=[
    0x0,
    0x61,
    0x73,
    0x6d,
] actual=[
    0x6e,
    0x6f,
    0x74,
    0x20,
] (at offset 0x0)
```

**Why it happens:** The file at `[execution] entry` is empty, corrupted, or not a valid WebAssembly binary (note that `omnirt` does not support WASI binaries).

**How to fix it:** Recompile your guest code to a `.wasm` binary (`wasm32-unknown-unknown` core module or `omnirt` WIT component, without WASI) and verify `[execution] entry` points to the compiled `.wasm` file.

### Missing required export (`run` or `memory`)

```text
error: the app can't be loaded: the module must export a function `run` that takes and returns nothing
```

```text
error: the app can't be loaded: the module must export its memory as `memory`, so host functions can read their arguments
```

**Why it happens:** Core WebAssembly modules must export a `run() -> ()` entry point, and any module that imports host functions taking pointers/lengths must also export linear memory as `memory`.

**How to fix it:** Export `#[unsafe(no_mangle)] pub extern "C" fn run()` and ensure linear memory is exported as `memory`.

### Unknown host import

```text
error: the app can't be loaded: the module imports `env.unknown_fn`, which omnirt doesn't offer (see docs/application-format.md)
```

**Why it happens:** The WebAssembly module imports a function from `env` or `omnirt` that the `omnirt` host does not provide (often caused by compiling with `std` or a C library that expects WASI/browser imports).

**How to fix it:** Build as `#![no_std]` or target only the host imports documented in [application-format.md](application-format.md).

### Host import has the wrong signature

```text
error: the app can't be loaded: the module imports `omnirt.log` with the wrong type: it should be (i32, i32)
```

**Why it happens:** The module declares an `omnirt.*` import whose parameter or return types do not match the host ABI.

**How to fix it:** Use the `omnirt-guest` crate wrappers instead of hand-writing `extern "C"` declarations, or match the exact signature shown in the error message.

### Undeclared capability or data point in `app.toml`

```text
error: the app can't be loaded: the app uses `omnirt.storage_get`, which needs the `storage` capability: add `storage = true` under [capabilities] in app.toml
```

```text
error: the app can't be loaded: the module uses `omnirt.data_point_get` but asks for no data points: add a data point under [capabilities] in app.toml, for example `data_points = ["person.full_name"]` (supported: person.full_name)
```

**Why it happens:** `omnirt` checks at load time that every host function or interface the app uses is declared in `app.toml` under `[capabilities]`.

**How to fix it:** Add the suggested capability (such as `storage = true` or `data_points = ["person.full_name"]`) under `[capabilities]` in `app.toml`.

---

## `omnirt run`

### Bundle or app folder not found

```text
error: couldn't read nonexistent.omni: nonexistent.omni: The system cannot find the file specified. (os error 2): The system cannot find the file specified. (os error 2)
```

**Why it happens:** The `.omni` bundle or directory path passed to `omnirt run` does not exist.

**How to fix it:** Check the path to your `.omni` bundle or app folder, or run `omnirt build` first to generate the `.omni` file.

### Corrupted archive, modified bundle file, or invalid signature

```text
error: couldn't read corrupt.omni: not a valid bundle: failed to read entire block
```

```text
error: couldn't read hash_mismatch.omni: `app.wasm` doesn't match its hash in the index: the bundle is corrupted or was changed
```

```text
error: couldn't read bad_sig.omni: invalid bundle signature: invalid key: not a valid Ed25519 public key: signature error: Cannot decompress Edwards point
```

**Why it happens:** The `.omni` archive is truncated, one of its files was modified after building (failing the BLAKE3 hash check), or its signature metadata was altered or corrupted.

**How to fix it:** Rebuild the bundle with `omnirt build`, re-sign it with `omnirt sign --key <FILE> <BUNDLE>`, or re-download an intact copy of the `.omni` file.

### Person file not found (`--person`)

```text
error: couldn't read the person file missing_person.toml: The system cannot find the file specified. (os error 2)
```

**Why it happens:** The file passed to `--person <FILE>` does not exist at that path.

**How to fix it:** Pass a valid path to a `person.toml` file, or use `--as student` / `--as faculty` to run with a built-in test person.

### Invalid TOML syntax, missing `full_name`, or unknown field in `--person` file

```text
error: bad_person_syntax.toml is not a valid person file: TOML parse error at line 1, column 19
  |
1 | full_name = "Asha
  |                   ^
invalid basic string, expected `"`
```

```text
error: bad_person_missing_name.toml is not a valid person file: TOML parse error at line 1, column 1
  |
1 | enrolment_number = "24117029"
  | ^
missing field `full_name`
```

```text
error: bad_person_unknown.toml is not a valid person file: TOML parse error at line 2, column 1
  |
2 | unknown_key = "x"
  | ^^^^^^^^^^^
unknown field `unknown_key`, expected one of `full_name`, `enrolment_number`, `roles`
```

**Why it happens:** The `--person` file has invalid TOML syntax, omits the required `full_name` field, or contains an unsupported key.

**How to fix it:** Ensure the file is valid TOML containing `full_name = "..."` and only optional `enrolment_number` and `roles` fields.

### Empty `full_name`, `enrolment_number`, or role in `--person` file

```text
error: bad_person_empty_name.toml is not a valid person file: `full_name` is empty
```

```text
error: bad_person_empty_enrol.toml is not a valid person file: `enrolment_number` is empty: leave it out instead
```

```text
error: bad_person_empty_role.toml is not a valid person file: `roles` has an empty role name
```

**Why it happens:** `full_name`, `enrolment_number` (when present), and every entry in `roles` must contain non-whitespace text.

**How to fix it:** Set a non-empty `full_name`, omit `enrolment_number` if the person does not have one, and remove blank entries from `roles`.

### Capability denied at runtime

```text
error: the app called `omnirt.storage_get`, which needs the `storage` capability, but it was not granted
If you trust this app, allow it with --grant storage
```

**Why it happens:** `omnirt run` denies every capability by default unless `--grant <capability>` is passed on the command line. If the app calls a capability at runtime that was not declared in `app.toml` at all, `omnirt` reports:

```text
The app doesn't ask for it: add `<setting>` under [capabilities] in app.toml
```

**How to fix it:** Make sure the capability is declared under `[capabilities]` in `app.toml`, and pass `--grant <capability>` when running the app (for example, `omnirt run app.omni --grant storage` or `--grant person.full_name`).

### Storage in use or damaged storage file

```text
error: storage for `demo` is in use; wait for the other run to finish: storage for `demo` is in use; wait for the other run to finish
```

```text
error: couldn't use storage at data_bad\demo\shared\storage.json: EOF while parsing a list at line 2 column 0: couldn't use storage at data_bad\demo\shared\storage.json: EOF while parsing a list at line 2 column 0
```

**Why it happens:** Two `omnirt run` processes tried to use the same app storage directory at the same time, or `<data-dir>/<app>/shared/storage.json` is corrupted or unreadable.

**How to fix it:** Wait for the other run to finish—or pass a separate `--data-dir <DIR>` for concurrent runs. If `storage.json` is damaged, fix or delete that file (or point `--data-dir` to a fresh directory) and re-run.

### Fuel, memory, time, or log limit exceeded

```text
error: fuel limit exceeded: the app used all 100 units of fuel: fuel limit exceeded: the app used all 100 units of fuel
```

```text
error: memory limit exceeded: the app asked for 1.2 MiB, the limit is 1 MiB: memory limit exceeded: the app asked for 1.2 MiB, the limit is 1 MiB
```

```text
error: time limit exceeded: the app ran for more than 3000 ms: time limit exceeded: the app ran for more than 3000 ms
```

```text
error: the app logged more than 1048576 bytes: the app logged more than 1048576 bytes
```

**Why it happens:** The app exceeded its instruction fuel, linear memory, wall-clock timeout, or 1 MiB stdout log cap (for example, due to an infinite loop, excessive logging, or a large allocation).

**How to fix it:** Fix runaway loops, noisy logging, or large allocations in the app, or raise `fuel`, `memory_mb`, or `timeout_ms` under `[limits]` in `app.toml` (up to the runtime maximums).

### App crashed (WebAssembly trap)

```text
error: the app crashed: wasm trap: wasm `unreachable` instruction executed
```

**Why it happens:** The guest WebAssembly code panicked, hit an assertion failure, divided by zero, or executed an `unreachable` instruction.

**How to fix it:** Check the panic or error log printed before the trap and fix the bug in your guest code.

### Trusted key verification failed on `run`

```text
error: signed.omni is signed by ed25519:058541bdbc13362ec2662b8bf134fcde7e1c8551937aeacca423b720fc4ad4c2, which is not in the trusted keys
```

**Why it happens:** `--trusted-key` was passed, and the bundle is unsigned, signed by a different key, or a directory was passed instead of a signed `.omni` bundle.

**How to fix it:** Pack and sign the bundle with `omnirt build` and `omnirt sign --key <FILE> <BUNDLE>`, and pass the matching public key (`ed25519:...` or `.pub` file) to `--trusted-key`.

---

## `omnirt verify`

### Bundle not found, corrupted, tampered, or invalid signature

```text
error: couldn't read missing.omni: missing.omni: The system cannot find the file specified. (os error 2): The system cannot find the file specified. (os error 2)
```

```text
error: couldn't read corrupt.omni: not a valid bundle: failed to read entire block
```

```text
error: couldn't read hash_mismatch.omni: `app.wasm` doesn't match its hash in the index: the bundle is corrupted or was changed
```

```text
error: couldn't read bad_sig.omni: invalid bundle signature: invalid key: not a valid Ed25519 public key: signature error: Cannot decompress Edwards point
```

**Why it happens:** The path passed to `omnirt verify` does not exist, the `.omni` archive is damaged, a file inside the bundle was modified after packing, or its signature was corrupted.

**How to fix it:** Verify the file path, rebuild with `omnirt build`, and re-sign with `omnirt sign --key <FILE> <BUNDLE>` if needed.

### Invalid `--trusted-key` value or file

```text
error: invalid --trusted-key `bad-key`: bad-key: The system cannot find the file specified. (os error 2): The system cannot find the file specified. (os error 2)
```

**Why it happens:** The argument to `--trusted-key` is neither a valid `ed25519:<hex>` public key nor a readable key file path.

**How to fix it:** Pass a valid `ed25519:...` public key string or the path to a `.pub` file generated by `omnirt keygen`.

### Unsigned bundle, folder, or untrusted signer

```text
error: valid.omni is not signed, and --trusted-key was given
```

```text
error: valid_app is an app folder, not a signed .omni bundle; pack and sign it first or omit --trusted-key
```

```text
error: signed.omni is signed by ed25519:058541bdbc13362ec2662b8bf134fcde7e1c8551937aeacca423b720fc4ad4c2, which is not in the trusted keys
```

**Why it happens:** `--trusted-key` requires a signed `.omni` bundle whose signature matches one of the trusted public keys.

**How to fix it:** Build the app with `omnirt build`, sign it with `omnirt sign --key <FILE> <BUNDLE>`, and pass the matching public key to `--trusted-key` (or omit `--trusted-key` when checking an unsigned bundle or app folder).

---

## `omnirt keygen` and `omnirt sign`

### Key file already exists (`omnirt keygen`)

```text
error: test.key already exists; refusing to overwrite an existing key
```

**Why it happens:** `omnirt keygen --output <FILE>` refuses to overwrite an existing private key (`<FILE>`) or public key (`<FILE>.pub`).

**How to fix it:** Choose a new output path outside your app folder (for example, `omnirt keygen -o release.key`) or move the existing key files first.

### Signing a folder instead of a `.omni` bundle (`omnirt sign`)

```text
error: valid_app is a folder, not a .omni bundle: run `omnirt build` first
```

**Why it happens:** `omnirt sign --key <FILE> <BUNDLE>` signs packed `.omni` bundles, not raw app directories.

**How to fix it:** Run `omnirt build` first to produce `<name>-<version>.omni`, then run `omnirt sign --key <FILE> <BUNDLE>`.

### Missing or invalid signing key (`omnirt sign`)

```text
error: couldn't read signing key missing.key: missing.key: The system cannot find the file specified. (os error 2): The system cannot find the file specified. (os error 2)
```

**Why it happens:** The private key file passed to `--key` (`-k`) does not exist, cannot be read, or is not a valid Ed25519 private key generated by `omnirt keygen`.

**How to fix it:** Generate a key pair with `omnirt keygen --output <FILE>` and pass that private key path to `omnirt sign --key <FILE> <BUNDLE>`.




