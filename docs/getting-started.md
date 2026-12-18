# Getting started

## 1. Install

You need Rust 1.97 or newer from [rustup](https://rustup.rs), and about 2 GB of free disk for the first build.

```sh
git clone https://github.com/IMGIITRoorkee/mergefest-openruntime.git
cd mergefest-openruntime
rustup target add wasm32-unknown-unknown
cargo install --path crates/cli
```

## 2. Make an app

```sh
openrt new greeter
cd greeter
cargo build --target wasm32-unknown-unknown --release
openrt run
```

It prints `Hello from greeter!`, then a summary of the run: how long it took, how much fuel it used, and what it was allowed to do. `--quiet` leaves the summary out.

The app is `src/lib.rs`, and `app.toml` describes it.

## 3. Bundle it

```sh
openrt build
openrt verify greeter-0.1.0.ort
openrt run greeter-0.1.0.ort
```

`build` prints the bundle's digest. Change one byte of the `.ort` file and `verify` refuses it.

## 4. Use storage

Change `src/lib.rs` to count its runs:

```rust
use openrt_guest::{log, storage};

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

Rebuild and run it. The app is stopped as soon as it touches storage, and openrt tells you why: `app.toml` doesn't ask for storage. Set `storage = true` under `[capabilities]` and try again. It's still stopped, because asking isn't enough. Whoever runs the app decides:

```sh
openrt run --grant storage --repeat 3
```

It counts 1, 2, 3. Each run starts with fresh memory, so the count can only come from storage.

## 5. Hit a limit

Put an endless loop (`loop {}`) in `run`, rebuild, and run it. It stops with "fuel limit exceeded". Set `fuel = 9_000_000_000_000` under `[limits]` and it is the time limit that stops it instead.

## Next

- [application-format.md](application-format.md): everything about `app.toml`, bundles and host functions.
- [capability-system.md](capability-system.md): how permissions work.
- [security-model.md](security-model.md): what the sandbox does and doesn't protect.
