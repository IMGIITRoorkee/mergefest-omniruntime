//! What the runtime refuses to load.

use omnirt_runtime::LoadError;

use crate::support::{bundle, bundle_of, load};

fn load_wat(wat: &str) -> Result<omnirt_runtime::App, LoadError> {
    load(&bundle_of("test_app", wat::parse_str(wat).unwrap(), ""))
}

#[test]
fn wasi_and_other_unknown_imports_are_refused() {
    let err = load(&bundle("wasi", "")).err().unwrap();
    assert!(matches!(err, LoadError::UnknownImport { .. }), "{err}");

    let err = load_wat(r#"(module (import "omnirt" "open_socket" (func)) (func (export "run")))"#)
        .err()
        .unwrap();
    assert!(matches!(err, LoadError::UnknownImport { .. }), "{err}");
}

#[test]
fn host_functions_must_have_the_right_type() {
    let err = load_wat(
        r#"(module (import "omnirt" "log" (func (param i64)))
                   (memory (export "memory") 1) (func (export "run")))"#,
    )
    .err()
    .unwrap();
    assert!(matches!(err, LoadError::WrongImportType { .. }), "{err}");
}

#[test]
fn the_app_must_export_run() {
    for wat in [
        r#"(module)"#,
        r#"(module (func (export "run") (param i32)))"#,
    ] {
        let err = load_wat(wat).err().unwrap();
        assert!(matches!(err, LoadError::MissingExport(_)), "{wat}: {err}");
    }
}

#[test]
fn only_valid_binary_modules_are_loaded() {
    // The text format, and a binary that's cut short.
    for wasm in [
        &br#"(module (func (export "run")))"#[..],
        b"\0asm\x01\0\0\0\x01\xff",
    ] {
        let err = load(&bundle_of("test_app", wasm.to_vec(), ""))
            .err()
            .unwrap();
        assert!(matches!(err, LoadError::InvalidModule(_)), "{err}");
    }
}

#[test]
fn a_module_may_have_only_one_memory() {
    let err = load_wat(r#"(module (memory (export "memory") 1) (memory 1) (func (export "run")))"#)
        .err()
        .unwrap();
    assert!(matches!(err, LoadError::InvalidModule(_)), "{err}");
}
