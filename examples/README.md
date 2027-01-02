# Examples

One C app and four Rust apps using [`omnirt-guest`](../crates/guest).

| App | Shows |
| --- | --- |
| [`hello-world`](hello-world) | The smallest app: logs one line. |
| [`hello-c`](hello-c) | Calls the same host logger from C without libc. |
| [`simple-counter`](simple-counter) | The storage capability: counts its own runs. |
| [`mess-menu`](mess-menu) | A data point: greets the person using it by name, read with `person.full_name`. |
| [`uppercase`](uppercase) | Input and output: gives back the text it's given, in capital letters. |

## Rust

Each Rust example is its own Cargo project, built for `wasm32-unknown-unknown`.

```sh
rustup target add wasm32-unknown-unknown    # once
cargo install --path crates/cli             # once, from the repo root

cd examples/hello-world
omnirt build
omnirt run
```

That prints `Hello from OmniRuntime!`. `simple-counter` asks for storage, so it only works when you allow it:

```sh
cd examples/simple-counter
omnirt build
data_dir="$(mktemp -d)"
omnirt run --grant storage --data-dir "$data_dir"
omnirt run --grant storage --data-dir "$data_dir"
omnirt run --grant storage --data-dir "$data_dir"
```

It prints "This app has run 1 time.", then 2, then 3. The count survives each `omnirt` process because the three commands share the same storage directory. If you omit `--data-dir`, the default is `.omnirt/storage` under the current working directory. Without `--grant storage`, the app stops when it touches storage.

`mess-menu` asks for the data point `person.full_name`: the name of the person using the app. There's no Omniport to say who that is, so give omnirt the test person in `person.toml`, and grant the data point:

```sh
cd examples/mess-menu
omnirt build
omnirt run --person person.toml --grant person.full_name
```

It prints "Hello, Rahul Sharma!" and the menu. Without `--grant person.full_name`, the app is stopped as soon as it asks for the name.

`uppercase` changes the text it's given and hands it back:

```sh
cd examples/uppercase
omnirt build
echo "rajma chawal" | omnirt run --quiet --input -
```

It prints "RAJMA CHAWAL". `--input FILE` reads a file instead.

## Component example

[hello-component](hello-component) uses the shared WIT logging interface. Follow the [component build instructions](../docs/component-model.md) to install wasm-tools and run it.

## C

Install Clang and LLD (`sudo apt install clang lld` on Ubuntu). Check that
`wasm-ld` is on your PATH. With `omnirt` installed as above, start at the repo root.

```sh
cd examples/hello-c
omnirt build
omnirt run
# Hello from C!
```

`omnirt build` invokes [build.sh](hello-c/build.sh), which runs this command after creating `target/`.

```sh
clang --target=wasm32 -nostdlib -Wl,--no-entry -Wl,--export=run -Wl,--export-memory \
    hello.c -o target/hello_c.wasm
```

- `--target=wasm32` compiles for WebAssembly with 32-bit pointers.
- `-nostdlib` skips startup files and standard libraries. The app needs no WASI imports.
- `-Wl,` passes each following option to the linker. `--no-entry` skips the usual
  `_start` entry point. OmniRuntime calls the function exported by `--export=run`.
- `--export-memory` lets the host read the greeting from the app's memory.
- `-o` writes the module at the path in `app.toml`.

[omnirt.h](hello-c/omnirt.h) declares the [host functions](../docs/application-format.md)
with their WebAssembly import names. Only the logger is used here. The byte count
excludes the trailing C string terminator.
