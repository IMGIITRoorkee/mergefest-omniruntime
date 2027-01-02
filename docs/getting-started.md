# Getting started

## 1. Install

You need Rust 1.97 or newer from [rustup](https://rustup.rs), and about 2 GB of free disk for the first build. If your toolchain is older or `cargo` reports that Rust 1.97 is required, run `rustup update`.

```sh
git clone https://github.com/IMGIITRoorkee/mergefest-omniruntime.git
cd mergefest-omniruntime
rustup target add wasm32-unknown-unknown
cargo install --path crates/cli
```

## 2. Make an app

```sh
omnirt new greeter
cd greeter
omnirt build
omnirt run
```

It prints `Hello from greeter!`, then a summary of the run: how long it took, how much fuel it used, its peak memory against `memory_mb`, and what it was allowed to do. `--quiet` leaves the summary out.

The app is `src/lib.rs`, and `app.toml` describes it. Its `Cargo.toml` uses the `omnirt-guest` release with the same version as your `omnirt`, for example `tag = "v0.1.0"`, so later commits to OmniRuntime don't change your app. After you install a newer `omnirt`, change the tag to match its `omnirt --version`.

If you installed `omnirt` from a clone, it can have features that aren't in a release yet. To use them in an app, replace the `git` and `tag` with a path to your clone: `omnirt-guest = { path = "../mergefest-omniruntime/crates/guest" }`.

## 3. Bundle it

```sh
omnirt build
omnirt verify greeter-0.1.0.omni
omnirt run greeter-0.1.0.omni
```

`build` runs the `[build]` command in `app.toml` first (pass `--no-build` to skip it), then packs the app and prints the bundle's digest. Change one byte of the `.omni` file and `verify` refuses it.

## 4. Use storage

Change `src/lib.rs` to count its runs:

```rust
use omnirt_guest::{log, storage};

#[unsafe(no_mangle)]
pub extern "C" fn run() {
    let runs: u64 = storage::get(b"runs")
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.parse().ok())
        .unwrap_or(0)
        + 1;
    let _ = storage::set(b"runs", runs.to_string().as_bytes());
    log(&format!("run number {runs}"));
}
```

Rebuild the Wasm module and run `omnirt verify`. The app is refused during loading
because `app.toml` doesn't ask for storage. Set `storage = true` under `[capabilities]`,
then run `omnirt verify` again. The app now loads. To let it use storage while it runs,
grant the capability on the command line:

```sh
omnirt run --grant storage --repeat 3
```

It counts 1, 2, 3. Each run starts with fresh memory, so the count can only come from storage.

## 5. Read who is using the app

An app can ask for information about the person using it, one *data point* at a time, using Omniport's names. Ask for the full name in `app.toml`:

```toml
[capabilities]
data_points = ["person.full_name"]
```

and read it in `src/lib.rs`:

```rust
match omnirt_guest::person::full_name() {
    Some(name) => omnirt_guest::log(&format!("Hello, {name}!")),
    None => omnirt_guest::log("Hello!"),
}
```

There's no Omniport to say who you are, so give omnirt a test person, and grant the data point:

```sh
omnirt run --as student --grant person.full_name
```

It prints `Hello, Test Student!`. Without `--grant person.full_name`, the app is stopped as soon as it asks. `examples/mess-menu` does the same with a person file, `omnirt run --person person.toml --grant person.full_name`.

## 6. Take an input and give an output

An app can be given some bytes and hand some back, like calling a function. Neither needs a capability. Put this in `run`:

```rust
if let Some(bytes) = omnirt_guest::input() {
    let text = String::from_utf8_lossy(&bytes).to_uppercase();
    let _ = omnirt_guest::set_output(text.as_bytes());
}
```

Rebuild, then give it some text:

```sh
echo "rajma chawal" | omnirt run --quiet --input -
```

It prints `RAJMA CHAWAL`. `--input FILE` reads a file instead. The input and the output can each be up to 1 MiB.

Logs and the output both go to stdout. To keep them apart in a script, use [`--json`](#json-output).

## 7. Hit a limit

Put an endless loop (`loop {}`) in `run`, rebuild, and run it. It stops with "fuel limit exceeded". Set `fuel = 9_000_000_000_000` under `[limits]` and it is the time limit that stops it instead.

## JSON output

Use `omnirt run --json` or `omnirt verify --json` to get one JSON object on
stdout. The [exit codes](#exit-codes) stay the same. App logs and notes go to
stderr, so a script can read stdout directly.

```sh
omnirt verify --json hello_world-0.1.0.omni
omnirt run --json --grant storage --repeat 3 >result.json 2>app.log
```

A successful verification gives the app name, version, bundle digest and
`signer` (the signer's public key or `null` for an unsigned bundle).
Both commands still enforce `--trusted-key` in JSON mode.
A successful run reports the number of runs, total fuel and elapsed milliseconds,
and the capabilities actually granted. `peak_memory_bytes` is the largest peak
across all runs (zero for `--repeat 0`). `memory_limit_bytes` is the configured
per-run memory limit in bytes. `output` is what the app handed back in the last run,
or `null` if it handed back nothing. If it isn't UTF-8 text, `output` is `null` and
`output_hex` has the bytes in hex. Even with `--quiet`, the JSON result is
printed. If a run fails, the command stops and prints only the failure object
on stdout.

These examples show a successful run, an exhausted fuel budget, a crash and a
refused storage request, each from a separate invocation.

```jsonl
{"elapsed_ms":0,"fuel_used":4,"granted":[],"memory_limit_bytes":67108864,"name":"hello","ok":true,"output":null,"peak_memory_bytes":65536,"runs":1,"version":"0.1.0"}
{"error":"fuel_limit","exit_code":6,"message":"fuel limit exceeded: the app used all 1000 units of fuel","ok":false}
{"error":"crash","exit_code":8,"message":"the app crashed: wasm trap: wasm `unreachable` instruction executed","ok":false}
{"error":"capability_denied","exit_code":4,"message":"the app called `omnirt.storage_get`, which needs the `storage` capability, but it was not granted\nIf you trust this app, allow it with --grant storage","ok":false}
```

Check `ok` first. On failure, branch on `error` or `exit_code`. The `message`
is for people and can change. The four limit errors are `memory_limit`,
`fuel_limit`, `time_limit` and `log_limit`. Other errors are `capability_denied`,
`crash`, `invalid_app`, `usage`, `host` and `other`.

## Exit codes

Scripts can check the exit status of `omnirt` without parsing stderr. In a shell,
use `echo $?` immediately after the command.

| Code | Meaning |
| --- | --- |
| 0 | Success, including help and version |
| 1 | Other failure, such as writing the output file, starting the runtime, or starting a `[build]` command |
| 2 | Invalid usage, including an invalid app name for `new`, an unreadable or malformed `--person` file, an `--input` that can't be read or is over 1 MiB, or an invalid `--trusted-key` or signing key |
| 3 | App or bundle could not be read, validated, built, verified against `--trusted-key`, or loaded |
| 4 | Capability denied |
| 5 | Memory limit exceeded |
| 6 | Fuel exhausted |
| 7 | Time limit exceeded |
| 8 | App crashed |
| 9 | Log limit exceeded |
| 10 | Other host function error |

## Next

- [application-format.md](application-format.md): everything about `app.toml`, bundles and host functions.
- [capability-system.md](capability-system.md): how permissions and data points work.
- [security-model.md](security-model.md): what the sandbox does and doesn't protect.
- [troubleshooting.md](troubleshooting.md): common `omnirt` errors, why they happen, and how to fix them.
