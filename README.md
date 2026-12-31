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

Download the archive and its matching `.sha256` file from the [Releases page](https://github.com/IMGIITRoorkee/mergefest-omniruntime/releases). Each archive contains `omnirt` and a `hello-world.omni` bundle you can run without installing Rust.

| Platform | Archive |
| --- | --- |
| Linux (x86-64) | `omnirt-linux-x86_64.tar.gz` |
| macOS (Apple Silicon) | `omnirt-macos-aarch64.tar.gz` |
| macOS (Intel) | `omnirt-macos-x86_64.tar.gz` |
| Windows (x86-64) | `omnirt-windows-x86_64.tar.gz` |

On Linux or macOS, open a terminal in the download directory. Substitute your archive name in the first line.

```sh
archive=omnirt-linux-x86_64.tar.gz
if command -v sha256sum >/dev/null; then
  sha256sum -c "$archive.sha256"
else
  shasum -a 256 -c "$archive.sha256"
fi &&
  tar -xzf "$archive" &&
  ./omnirt run --quiet hello-world.omni
```

On Windows, open PowerShell in the download directory.

```powershell
$archive = 'omnirt-windows-x86_64.tar.gz'
$expected = (Get-Content "$archive.sha256" -Raw).Split(' ')[0]
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $expected) { throw 'Checksum mismatch' }
tar -xzf $archive
if ($LASTEXITCODE -ne 0) { throw 'Could not extract the archive' }
.\omnirt.exe run --quiet hello-world.omni
```

Check that the checksum passes before extracting. The last command prints
`Hello from OmniRuntime!`. To use `omnirt` from any folder, put the extracted
executable in a directory on your `PATH`.

On macOS, Gatekeeper may block the unsigned `omnirt` binary from a browser
download. After verifying the archive checksum, run this in the directory
containing the extracted binary, then retry the `omnirt` command.

```sh
xattr -d com.apple.quarantine omnirt
```

In Finder, you can also right-click `omnirt` and choose **Open** where
available. If macOS blocks it, look for **Open Anyway** under **Privacy &
Security** in System Settings after trying to open it.

On Windows, Microsoft Defender SmartScreen may show a warning when you run
`omnirt.exe`.

### Build from source

You need Rust 1.97 or newer to build OmniRuntime or develop Rust apps.

```sh
git clone https://github.com/IMGIITRoorkee/mergefest-omniruntime.git
cd mergefest-omniruntime
rustup target add wasm32-unknown-unknown
cargo install --path crates/cli

cd examples/hello-world
omnirt build
omnirt run
```

| Command | What it does |
| --- | --- |
| `omnirt new <name>` | Creates a new Rust app |
| `omnirt build [folder]` | Checks an app and packs it into `<name>-<version>.omni` |
| `omnirt run [bundle or folder]` | Runs an app. `--grant storage` allows storage, `--grant clock` lets it read the time, `--grant person.full_name` allows a data point, `--person person.toml` or `--as student` runs it as a test person, `--repeat 3` runs it three times |
| `omnirt verify [bundle or folder]` | Checks a bundle or app without running it |

[docs/getting-started.md](docs/getting-started.md) walks through writing your own app.

## How it fits together

```mermaid
flowchart LR
    subgraph author["App author"]
        src["App code<br/>Rust to .wasm"]
        man["app.toml<br/>limits, permissions"]
    end

    subgraph omnirt["omnirt"]
        build["build<br/>check and pack<br/>into .omni"]
        run["run<br/>verify BLAKE3 hashes<br/>Wasmtime sandbox<br/>memory, fuel, time limits"]
        check{"Capability<br/>granted?"}
        host["Host functions<br/>log, storage, data_point_get,<br/>clock_now, input_get, output_set"]
    end

    store[("Storage<br/>per app")]
    person["Test person"]
    omniport["Omniport<br/>not connected yet"]

    src --> build
    man --> build
    build -->|".omni"| run
    run -->|"host call"| check
    check -->|"yes"| host
    host --> store
    host --> person
    omniport -.->|"will decide grants"| check
```

| Crate | What it does |
| --- | --- |
| [`manifest`](crates/manifest) | Reads and checks `app.toml` |
| [`bundle`](crates/bundle) | Packs an app into a `.omni` file, and checks and unpacks it |
| [`runtime`](crates/runtime) | Runs apps with Wasmtime, with memory, fuel and time limits |
| [`host`](crates/host) | The functions apps can call, the permission checks that guard them, storage, and the execution context (who a run is for) |
| [`cli`](crates/cli) | The `omnirt` command |
| [`guest`](crates/guest) | Used by apps, not by omnirt: Rust wrappers for the host functions |

[docs/architecture.md](docs/architecture.md) explains how they work together, [docs/security-model.md](docs/security-model.md) says what the sandbox does and doesn't protect against, and [docs/troubleshooting.md](docs/troubleshooting.md) lists common error messages and how to fix them.

## Omniport

OmniRuntime is built to run apps for Omniport, IMG's platform behind Channel i. These are Omniport's core repos. They are GPL-3.0 and this repo is MIT, so read them to learn Omniport's conventions, but don't copy their code here.

| Repo | What it is |
| --- | --- |
| [omniport-backend](https://github.com/IMGIITRoorkee/omniport-backend) | The Django core. It finds apps in `omniport/core/discovery` |
| [omniport-frontend](https://github.com/IMGIITRoorkee/omniport-frontend) | The React frontend |
| [omniport-frontend-formula-one](https://github.com/IMGIITRoorkee/omniport-frontend-formula-one) | Formula One, the shared UI component library |
| [omniport-shell](https://github.com/IMGIITRoorkee/omniport-shell) | Customisations that tailor Omniport to IIT Roorkee |
| [omniport-docker](https://github.com/IMGIITRoorkee/omniport-docker) | Docker setup to run Omniport locally and in deployment |
| [omniport-docs](https://github.com/IMGIITRoorkee/omniport-docs) | Omniport's documentation |
| [omniport-app-template](https://github.com/IMGIITRoorkee/omniport-app-template) | The layout every Omniport app follows |

Connecting OmniRuntime to Omniport is tracked in [#43](https://github.com/IMGIITRoorkee/mergefest-omniruntime/issues/43).

## Contributing

This repo is part of MergeFest by IMG, IIT Roorkee. Start with [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).
