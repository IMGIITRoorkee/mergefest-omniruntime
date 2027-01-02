# Running a WebAssembly component

This prototype keeps the core module ABI available alongside a typed component
ABI. Existing bundles, manifests, grants and CLI commands need no migration.
New component authors can use generated bindings for strings and byte lists.
The trade-off is an extra build tool and a larger Wasmtime build.

## Try it

Use the repository's Rust toolchain, install the wasm32 target and put the
[wasm-tools 1.264.0 release binary](https://github.com/bytecodealliance/wasm-tools/releases/tag/v1.264.0)
for your platform on PATH. The guest pins wit-bindgen to 0.64.1.

```sh
rustup target add wasm32-unknown-unknown
cargo build -p omnirt-cli
export PATH="$PWD/target/debug:$PATH"
cd examples/hello-component
omnirt build
omnirt verify hello_component-0.1.0.omni
omnirt run --quiet hello_component-0.1.0.omni
# Hello from a component!
```

Review the build command before building a folder. It runs locally with your
permissions. Here it compiles a Rust cdylib and runs `wasm-tools component new`.
Keep the component type metadata in the intermediate module. Running an
already built bundle requires neither the Rust toolchain nor wasm-tools.

## Contract

[The shared WIT file](../wit/omnirt.wit) defines the versioned world for both
the guest and Wasmtime. Export a synchronous `run: func()`. The example only
imports logging. To inspect the actual imports, run
`wasm-tools component wit target/hello.component.wasm`.

| Interface in omnirt:app@0.1.0 | Load requirement | Call behavior |
| --- | --- | --- |
| logging | None | UTF-8 strings share the 1 MiB log budget. |
| storage | Declare storage | Requires a grant. Byte keys and values use the existing per-app store. A missing key returns none. Deleting a key returns whether it existed. Invalid keys and quota errors are typed results. |
| clock | Declare clock | Requires a grant. `now` returns whole seconds since 1970-01-01 00:00 UTC as a `u64`, and the same time for the whole run. |
| data-points | Declare at least one data point | The requested name must be supported and granted. Missing person or value returns none. |
| io | None | `input` returns the run's input, or none. `set-output` sets its output, and gives `too-large` for more than 1 MiB. |

## Loading and execution

The component header (`00 61 73 6d 0d 00 01 00`) selects Wasmtime's synchronous
component loader. Other entries go through the original core module loader.
Verification checks declarations and rejects unknown imports including WASI.
The generated bindings check the run signature before instantiation.
No async runtime or WASI linker is enabled.

Both paths create a fresh store per run. Fuel and epoch deadlines start before
instantiation and cover the entry call. Each inner module can have one memory.
The limiter charges initial allocations and growth across all memories in the
store, rolling back failed growth. This bounds guest linear memory, not total
process memory. Compilation and host allocations are separate costs.

## Rollout

Keep the component interface opt-in. Compare build times, bundle sizes and
language tooling before making it the default. Version future incompatible WIT
changes separately and retain the existing core example tests in CI.
