# OmniRuntime

OmniRuntime runs other people's code safely, and is built to run small apps for [Omniport](https://github.com/IMGIITRoorkee/omniport-backend). An app is a WebAssembly module plus an `app.toml` that says what it is, how much memory and time it may use, and what it would like to be allowed to do. `omnirt` packs the app into one file, checks it, and runs it in a sandbox where it can only use what the person running it has allowed.

```console
$ omnirt run hello_world-0.1.0.omni
Hello from OmniRuntime!
```

New here? [what-is-omniruntime.md](what-is-omniruntime.md) explains what it's for, with an example.

## Where it's going

Omniport, IMG's platform for IIT Roorkee, could let student teams add their own small apps, such as a mess menu. But Omniport can't hand code it didn't write free run of its servers and its users' data.

OmniRuntime aims to be the sandbox those apps run in. Each app gets only the limits and permissions it's given, and information about the person using it, such as their name, only one approved *data point* at a time, named as Omniport names it.

v0.1 proves the whole path works: write an app, describe it, bundle it, check it, and run it with limits and permissions enforced, as a made-up test person. It isn't connected to Omniport yet. The [roadmap](docs/development-roadmap.md) lists what's done and what's still open, and most of it is an issue you can pick up.

## Try it

You need Rust 1.97 or newer.

```sh
git clone https://github.com/IMGIITRoorkee/mergefest-omniruntime.git
cd mergefest-omniruntime
rustup target add wasm32-unknown-unknown
cargo install --path crates/cli

cd examples/hello-world
cargo build --target wasm32-unknown-unknown --release
omnirt run
```

| Command | What it does |
| --- | --- |
| `omnirt new <name>` | Creates a new Rust app |
| `omnirt build [folder]` | Checks an app and packs it into `<name>-<version>.omni` |
| `omnirt run [bundle or folder]` | Runs an app. `--grant storage` allows storage, `--grant person.full_name` allows a data point, `--person person.toml` or `--as student` runs it as a test person, `--repeat 3` runs it three times |
| `omnirt verify [bundle or folder]` | Checks a bundle or app without running it |

[docs/getting-started.md](docs/getting-started.md) walks through writing your own app.

## How it fits together

```mermaid
flowchart LR
    subgraph author["App author"]
        src["App code<br/>Rust, built to .wasm"]
        man["app.toml<br/>limits and permissions"]
    end

    subgraph omnirt["omnirt runs this"]
        build["omnirt build<br/>check and pack"]
        bundle[".omni bundle<br/>BLAKE3 hash of every file"]
        load["omnirt verify and run<br/>check hashes and manifest"]
        sandbox["Wasmtime sandbox<br/>memory, fuel and time limits<br/>fresh instance every run"]
        check{"Capability check<br/>did the host grant it?"}
        host["Host functions<br/>log, storage, data_point_get"]
    end

    store[("Storage<br/>in memory, one per app")]
    person["Person using the app<br/>test person for now"]
    grant["Grants<br/>--grant flags"]
    omniport["Omniport<br/>not connected yet"]

    src --> build
    man --> build
    build --> bundle
    bundle --> load
    load --> sandbox
    sandbox -->|"host call"| check
    check -->|"allowed"| host
    host --> store
    host --> person
    grant -.-> check
    omniport -.->|"will decide the grants"| grant
```

| Crate | What it does |
| --- | --- |
| [`manifest`](crates/manifest) | Reads and checks `app.toml` |
| [`bundle`](crates/bundle) | Packs an app into a `.omni` file, and checks and unpacks it |
| [`runtime`](crates/runtime) | Runs apps with Wasmtime, with memory, fuel and time limits |
| [`host`](crates/host) | The functions apps can call, the permission checks that guard them, storage, and the execution context (who a run is for) |
| [`cli`](crates/cli) | The `omnirt` command |
| [`guest`](crates/guest) | Used by apps, not by omnirt: Rust wrappers for the host functions |

[docs/architecture.md](docs/architecture.md) explains how they work together, and [docs/security-model.md](docs/security-model.md) says what the sandbox does and doesn't protect against.

## Contributing

This repo is part of MergeFest by IMG, IIT Roorkee. Start with [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).
