# Examples

Two small apps, written in Rust with [`openrt-guest`](../crates/guest).

| App | Shows |
| --- | --- |
| [`hello-world`](hello-world) | The smallest app: logs one line. |
| [`simple-counter`](simple-counter) | The storage capability: counts its own runs. |

Each one is its own Cargo project, built for `wasm32-unknown-unknown`.

```sh
rustup target add wasm32-unknown-unknown    # once
cargo install --path crates/cli             # once, from the repo root

cd examples/hello-world
cargo build --target wasm32-unknown-unknown --release
openrt run
```

That prints `Hello from OpenRuntime!`. `simple-counter` asks for storage, so it only works when you allow it:

```sh
cd examples/simple-counter
cargo build --target wasm32-unknown-unknown --release
openrt run --grant storage --repeat 3
```

It prints "This app has run 1 time.", then 2, then 3. Each run starts with fresh memory, so the count can only come from storage. Storage is kept in memory for as long as `openrt` runs, so a new `openrt run` starts again from 1. Without `--grant storage`, the app is stopped the moment it touches storage.
