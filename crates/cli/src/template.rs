//! The files `openrt new` creates.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// Where apps get `openrt-guest` from until it is published on crates.io.
const GUEST_GIT: &str = "https://github.com/IMGIITRoorkee/mergefest-openruntime";

/// The template files, with `{name}` and `{crate_name}` to fill in.
const FILES: &[(&str, &str)] = &[
    (
        "app.toml",
        r#"manifest_version = 1

[app]
name = "{name}"
version = "0.1.0"
description = "A new OpenRuntime app"

[execution]
# Built by `cargo build --target wasm32-unknown-unknown --release`.
entry = "target/wasm32-unknown-unknown/release/{crate_name}.wasm"

[limits]
memory_mb = 64
timeout_ms = 3000

[capabilities]
storage = false
"#,
    ),
    (
        "Cargo.toml",
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
openrt-guest = { git = "{guest_git}" }

[profile.release]
opt-level = "s"
lto = true
strip = true

# Keeps this app out of any Cargo workspace it is created inside.
[workspace]
"#,
    ),
    (
        "src/lib.rs",
        r#"//! {name}: an OpenRuntime app.

/// openrt calls this when the app runs.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    openrt_guest::log("Hello from {name}!");
}
"#,
    ),
    (".gitignore", "target/\n*.ort\n.openrt/\n"),
    (
        "README.md",
        r#"# {name}

An app for [OpenRuntime]({guest_git}).

```sh
rustup target add wasm32-unknown-unknown   # once
cargo build --target wasm32-unknown-unknown --release
openrt run      # run it
openrt build    # pack it into {name}-0.1.0.ort
```
"#,
    ),
];

/// Creates a new app called `name` in `dir`, which must not exist yet.
pub fn create(dir: &Path, name: &str) -> Result<()> {
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    let crate_name = name.replace('-', "_");
    for (path, text) in FILES {
        let target = dir.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("couldn't create {}", parent.display()))?;
        }
        let text = text
            .replace("{name}", name)
            .replace("{crate_name}", &crate_name)
            .replace("{guest_git}", GUEST_GIT);
        fs::write(&target, text).with_context(|| format!("couldn't write {}", target.display()))?;
    }
    Ok(())
}
