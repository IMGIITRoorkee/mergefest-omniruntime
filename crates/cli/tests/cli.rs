//! Runs the real `openrt` command, as a user would.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn openrt(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_openrt"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("openrt runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn build_verify_and_run_hello_world() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("hello-world");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.toml"),
        "manifest_version = 1\n[app]\nname = \"hello-world\"\nversion = \"0.1.0\"\n\
         [execution]\nentry = \"app.wasm\"\n",
    )
    .unwrap();
    let hello = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/hello.wat");
    fs::write(app.join("app.wasm"), wat::parse_file(hello).unwrap()).unwrap();

    let built = openrt(dir.path(), &["build", "hello-world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let bundle = "hello-world/hello-world-0.1.0.ort";

    let verified = openrt(dir.path(), &["verify", bundle]);
    assert!(verified.status.success(), "{}", stderr(&verified));

    let ran = openrt(dir.path(), &["run", "--quiet", bundle]);
    assert!(ran.status.success(), "{}", stderr(&ran));
    assert_eq!(stdout(&ran), "Hello from OpenRuntime!\n");
}

#[test]
fn new_creates_an_app_with_a_valid_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let created = openrt(dir.path(), &["new", "my-app"]);
    assert!(created.status.success(), "{}", stderr(&created));

    let manifest = openrt_manifest::Manifest::from_path(dir.path().join("my-app/app.toml"));
    assert_eq!(manifest.unwrap().name, "my-app");
    assert!(dir.path().join("my-app/src/lib.rs").is_file());
}
