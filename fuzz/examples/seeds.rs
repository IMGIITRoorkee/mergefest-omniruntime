//! Writes the files the fuzzer starts from to `fuzz/corpus/`: every example's `app.toml` and
//! one that uses every field, and a bundle of each in both formats, signed and unsigned.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;

use omnirt_bundle::{Bundle, BundleFormat, MANIFEST_PATH, SigningKey};
use omnirt_manifest::Manifest;

/// The smallest valid module. Reading a bundle doesn't look inside it.
const WASM: &[u8] = b"\0asm\x01\0\0\0";

/// The examples leave some fields out.
const EVERY_FIELD: &str = r#"manifest_version = 1
[app]
name = "every_field"
version = "1.2.3-beta.4+build.5"
description = "Uses every field"
[build]
command = ["cargo", "build"]
[execution]
entry = "out/app.wasm"
[limits]
memory_mb = 64
timeout_ms = 3000
fuel = 1000000000
storage_kb = 1024
[capabilities]
storage = true
clock = true
data_points = ["person.full_name"]
"#;

fn main() -> Result<(), Box<dyn Error>> {
    let fuzz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifests = fuzz.join("corpus/manifest");
    let bundles = fuzz.join("corpus/bundle");
    fs::create_dir_all(&manifests)?;
    fs::create_dir_all(&bundles)?;

    let mut apps = vec![("every-field".to_owned(), EVERY_FIELD.as_bytes().to_vec())];
    for example in fs::read_dir(fuzz.join("../examples"))? {
        let example = example?;
        if let Ok(toml) = fs::read(example.path().join(MANIFEST_PATH)) {
            let name = example.file_name().to_string_lossy().into_owned();
            apps.push((name, toml));
        }
    }

    let key = SigningKey::from_bytes([7; 32]);
    for (name, toml) in apps {
        fs::write(manifests.join(format!("{name}.toml")), &toml)?;

        let entry = Manifest::from_slice(&toml)?.entry;
        let bundle = Bundle::from_files(BTreeMap::from([
            (MANIFEST_PATH.to_owned(), toml),
            (entry, WASM.to_vec()),
            ("assets/menu.txt".to_owned(), b"Poha\n".to_vec()),
            ("assets/menu/sunday.txt".to_owned(), b"Dosa\n".to_vec()),
        ]))?;
        for format in [BundleFormat::V1, BundleFormat::V2] {
            let path = bundles.join(format!("{name}-{format}"));
            bundle.write_to_path_with_format(path.with_extension("omni"), format)?;
            bundle
                .sign(&key)
                .write_to_path_with_format(path.with_extension("signed.omni"), format)?;
        }
    }
    println!(
        "Wrote the starting files to {}",
        fuzz.join("corpus").display()
    );
    Ok(())
}
