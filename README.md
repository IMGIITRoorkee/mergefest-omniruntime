# OpenRuntime

OpenRuntime runs other people's code safely. An app is a WebAssembly module plus an `app.toml` that says what it is, how much memory and time it may use, and what it would like to be allowed to do. `openrt` packs the app into one file, checks it, and runs it in a sandbox where it can only use what the person running it has allowed.

```console
$ openrt run hello-world-0.1.0.ort
Hello from OpenRuntime!
```

## Where it's going

Plenty of software needs to run code it didn't write: plugins, user scripts, add-ons. Usually the choice is to trust that code completely, or to put it in a container, which is heavy and slow to start.

OpenRuntime aims to be a small runtime for that job. v0.1 proves the whole path works: write an app, describe it, bundle it, check it, and run it with limits and permissions enforced. The [roadmap](docs/development-roadmap.md) lists what's done and what's still open, and most of it is an issue you can pick up.

## Try it

You need Rust 1.97 or newer.

```sh
git clone https://github.com/IMGIITRoorkee/mergefest-openruntime.git
cd mergefest-openruntime
rustup target add wasm32-unknown-unknown
cargo install --path crates/cli

cd examples/hello-world
cargo build --target wasm32-unknown-unknown --release
openrt run
```

| Command | What it does |
| --- | --- |
| `openrt new <name>` | Creates a new Rust app |
| `openrt build [folder]` | Checks an app and packs it into `<name>-<version>.ort` |
| `openrt run [bundle or folder]` | Runs an app. `--grant storage` allows storage, `--repeat 3` runs it three times |
| `openrt verify [bundle or folder]` | Checks a bundle or app without running it |

[docs/getting-started.md](docs/getting-started.md) walks through writing your own app.

## How it fits together

| Crate | What it does |
| --- | --- |
| [`manifest`](crates/manifest) | Reads and checks `app.toml` |
| [`bundle`](crates/bundle) | Packs an app into a `.ort` file, and checks and unpacks it |
| [`runtime`](crates/runtime) | Runs apps with Wasmtime, with memory, fuel and time limits |
| [`host`](crates/host) | The functions apps can call, the permission checks that guard them, and storage |
| [`cli`](crates/cli) | The `openrt` command |
| [`guest`](crates/guest) | Used by apps, not by openrt: Rust wrappers for the host functions |

[docs/architecture.md](docs/architecture.md) explains how they work together, and [docs/security-model.md](docs/security-model.md) says what the sandbox does and doesn't protect against.

## Contributing

This repo is part of MergeFest by IMG, IIT Roorkee. Start with [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).
