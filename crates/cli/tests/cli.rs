//! Runs the real `omnirt` command, as a user would.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn omnirt(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_omnirt"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("omnirt runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Makes app folder `name` in `dir`, running `tests/fixtures/<fixture>.wat`, with `extra`
/// added to its `app.toml`.
fn make_app(dir: &Path, name: &str, fixture: &str, extra: &str) {
    let app = dir.join(name);
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.toml"),
        format!(
            "manifest_version = 1\n[app]\nname = \"{name}\"\nversion = \"0.1.0\"\n\
             [execution]\nentry = \"app.wasm\"\n{extra}"
        ),
    )
    .unwrap();
    let wat = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../tests/fixtures/{fixture}.wat"));
    fs::write(app.join("app.wasm"), wat::parse_file(wat).unwrap()).unwrap();
}

#[test]
fn build_verify_and_run_hello_world() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello_world", "hello", "");

    let built = omnirt(dir.path(), &["build", "hello_world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let bundle = "hello_world/hello_world-0.1.0.omni";

    let verified = omnirt(dir.path(), &["verify", bundle]);
    assert!(verified.status.success(), "{}", stderr(&verified));

    let ran = omnirt(dir.path(), &["run", "--quiet", bundle]);
    assert!(ran.status.success(), "{}", stderr(&ran));
    assert_eq!(stdout(&ran), "Hello from OmniRuntime!\n");
}

#[test]
fn run_persists_storage_between_processes_and_isolates_apps() {
    let dir = tempfile::tempdir().unwrap();
    let extra = "[capabilities]\nstorage = true\n";
    make_app(dir.path(), "first", "counter", extra);
    make_app(dir.path(), "second", "counter", extra);

    let denied = omnirt(dir.path(), &["run", "first", "--quiet"]);
    assert_eq!(denied.status.code(), Some(4));
    let default_root = dir.path().join(".omnirt/storage");
    assert!(!default_root.exists());

    for expected in ["count: 1\n", "count: 2\n"] {
        let ran = omnirt(
            dir.path(),
            &["run", "first", "--quiet", "--grant", "storage"],
        );
        assert!(ran.status.success(), "{}", stderr(&ran));
        assert_eq!(stdout(&ran), expected);
    }
    assert!(default_root.join("first/shared/storage.json").is_file());

    for (app, expected) in [("first", "count: 1\n"), ("second", "count: 1\n")] {
        let ran = omnirt(
            dir.path(),
            &[
                "run",
                app,
                "--quiet",
                "--grant",
                "storage",
                "--data-dir",
                "state",
            ],
        );
        assert!(ran.status.success(), "{}", stderr(&ran));
        assert_eq!(stdout(&ran), expected);
        assert!(
            dir.path()
                .join("state")
                .join(app)
                .join("shared/storage.json")
                .is_file()
        );
    }
}

#[test]
fn run_reports_locked_storage_across_processes() {
    let dir = tempfile::tempdir().unwrap();
    make_app(
        dir.path(),
        "counter",
        "counter",
        "[capabilities]\nstorage = true\n",
    );
    let shared = dir.path().join("state/counter/shared");
    fs::create_dir_all(&shared).unwrap();
    let lock = fs::File::create(shared.join("storage.lock")).unwrap();
    lock.try_lock().unwrap();

    let args = [
        "run",
        "counter",
        "--quiet",
        "--grant",
        "storage",
        "--data-dir",
        "state",
    ];
    let busy = omnirt(dir.path(), &args);
    assert!(!busy.status.success());
    assert!(stderr(&busy).contains("storage for `counter` is in use"));
    assert!(!shared.join("storage.json").exists());
    drop(lock);

    let ran = omnirt(dir.path(), &args);
    assert!(ran.status.success(), "{}", stderr(&ran));
    assert_eq!(stdout(&ran), "count: 1\n");
}

#[test]
fn build_and_verify_refuse_an_undeclared_storage_import() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "counter", "counter", "");
    let app = dir.path().join("counter");
    let bundle = "counter/counter-0.1.0.omni";

    let built = omnirt(dir.path(), &["build", "counter"]);
    assert!(!built.status.success());
    assert!(!dir.path().join(bundle).exists());
    let verified_folder = omnirt(dir.path(), &["verify", "counter"]);

    // A bundle made without the load-time check must also be refused.
    omnirt_bundle::Bundle::from_dir(&app)
        .unwrap()
        .write_to_path(dir.path().join(bundle))
        .unwrap();
    let verified_bundle = omnirt(dir.path(), &["verify", bundle]);

    for refused in [built, verified_folder, verified_bundle] {
        assert!(!refused.status.success());
        let error = stderr(&refused);
        assert!(error.contains("omnirt.storage_get"), "{error}");
        assert_eq!(
            error.matches("needs the `storage` capability").count(),
            1,
            "{error}"
        );
        assert!(
            error.contains("add `storage = true` under [capabilities] in app.toml"),
            "{error}"
        );
    }
}

#[test]
fn verify_reports_all_manifest_value_problems_once() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("app.toml"),
        r#"
manifest_version = 1

[app]
name = "Hello World"
version = "0.1.0"

[execution]
entry = "../app.wasm"

[limits]
memory_mb = 0
"#,
    )
    .unwrap();

    let output = omnirt(dir.path(), &["verify"]);
    assert_eq!(output.status.code(), Some(3));
    let error = stderr(&output);
    let lines: Vec<_> = error.lines().collect();
    assert_eq!(lines.len(), 4, "{error}");
    assert!(lines[0].ends_with("app.toml has 3 problems:"), "{error}");
    assert!(lines[1].starts_with("  - `app.name`: "), "{error}");
    assert!(lines[2].starts_with("  - `execution.entry`: "), "{error}");
    assert_eq!(lines[3], "  - `limits.memory_mb`: must be from 1 to 4096");
}

#[test]
fn new_creates_an_app_with_a_valid_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let created = omnirt(dir.path(), &["new", "my_app"]);
    assert!(created.status.success(), "{}", stderr(&created));

    let cargo_toml = fs::read_to_string(dir.path().join("my_app/Cargo.toml")).unwrap();
    assert!(
        cargo_toml.contains("rust-version = \"1.97\""),
        "{cargo_toml}"
    );

    let manifest = omnirt_manifest::Manifest::from_path(dir.path().join("my_app/app.toml"));
    assert_eq!(manifest.unwrap().name, "my_app");
    assert!(dir.path().join("my_app/src/lib.rs").is_file());
    assert!(
        fs::read_to_string(dir.path().join("my_app/.gitignore"))
            .unwrap()
            .contains("*.key")
    );

    // Omniport app names can't have hyphens.
    let refused = omnirt(dir.path(), &["new", "my-app"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(
        stderr(&refused).contains("underscores"),
        "{}",
        stderr(&refused)
    );
}

#[test]
fn new_pins_the_guest_crate_to_this_omnirts_release() {
    let dir = tempfile::tempdir().unwrap();
    let created = omnirt(dir.path(), &["new", "my_app"]);
    assert!(created.status.success(), "{}", stderr(&created));

    let version = stdout(&omnirt(dir.path(), &["--version"]));
    let version = version.trim().strip_prefix("omnirt ").unwrap();
    let text = fs::read_to_string(dir.path().join("my_app/Cargo.toml")).unwrap();
    let cargo: toml::Table = text.parse().unwrap();
    let guest = &cargo["dependencies"]["omnirt-guest"];
    assert_eq!(guest["tag"].as_str(), Some(&*format!("v{version}")));
    assert_eq!(
        guest["git"].as_str(),
        Some("https://github.com/IMGIITRoorkee/mergefest-omniruntime")
    );
}

const ASKS_FOR_NAME: &str = "[capabilities]\ndata_points = [\"person.full_name\"]\n";

#[test]
fn an_app_reads_the_test_persons_name_only_when_granted() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "mess_menu", "person-name", ASKS_FOR_NAME);
    fs::write(
        dir.path().join("person.toml"),
        "full_name = \"Rahul Sharma\"\nenrolment_number = \"24117029\"\nroles = [\"Student\"]\n",
    )
    .unwrap();

    let granted = omnirt(
        dir.path(),
        &[
            "run",
            "mess_menu",
            "--person",
            "person.toml",
            "--grant",
            "person.full_name",
        ],
    );
    assert!(granted.status.success(), "{}", stderr(&granted));
    assert_eq!(stdout(&granted), "Rahul Sharma\n");
    assert!(stderr(&granted).contains("Ran as Rahul Sharma (test person)"));

    let as_student = omnirt(
        dir.path(),
        &[
            "run",
            "--quiet",
            "mess_menu",
            "--as",
            "student",
            "--grant",
            "person.full_name",
        ],
    );
    assert!(as_student.status.success(), "{}", stderr(&as_student));
    assert_eq!(stdout(&as_student), "Test Student\n");

    let refused = omnirt(dir.path(), &["run", "mess_menu", "--person", "person.toml"]);
    assert_eq!(refused.status.code(), Some(4));
    assert!(stdout(&refused).is_empty());
    assert!(
        stderr(&refused).contains("allow it with --grant person.full_name"),
        "{}",
        stderr(&refused)
    );
}

#[test]
fn an_app_reads_the_time_only_when_granted() {
    let dir = tempfile::tempdir().unwrap();
    make_app(
        dir.path(),
        "what_time",
        "clock",
        "[capabilities]\nclock = true\n",
    );
    let seconds = || {
        let now = std::time::SystemTime::now();
        now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    };

    let before = seconds();
    let granted = omnirt(
        dir.path(),
        &["run", "--quiet", "what_time", "--grant", "clock"],
    );
    assert!(granted.status.success(), "{}", stderr(&granted));
    let time: u64 = stdout(&granted).trim().parse().unwrap();
    assert!((before..=seconds()).contains(&time), "{time}");

    let refused = omnirt(dir.path(), &["run", "what_time"]);
    assert_eq!(refused.status.code(), Some(4));
    assert!(stdout(&refused).is_empty());
    assert!(
        stderr(&refused).contains("allow it with --grant clock"),
        "{}",
        stderr(&refused)
    );
}

#[test]
fn an_app_that_doesnt_ask_for_a_data_point_is_told_how_to() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "mess_menu", "person-name", "");

    let refused = omnirt(
        dir.path(),
        &[
            "run",
            "mess_menu",
            "--as",
            "student",
            "--grant",
            "person.full_name",
        ],
    );
    assert_eq!(refused.status.code(), Some(3));
    assert!(stdout(&refused).is_empty());
    let error = stderr(&refused);
    assert!(error.contains("omnirt.data_point_get"), "{error}");
    assert!(error.contains("asks for no data points"), "{error}");
    assert!(
        error.contains(r#"`data_points = ["person.full_name"]`"#),
        "{error}"
    );
    assert!(error.contains("supported: person.full_name"), "{error}");
}

#[test]
fn a_missing_or_malformed_person_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "mess_menu", "person-name", ASKS_FOR_NAME);
    fs::write(dir.path().join("no-name.toml"), "roles = [\"Student\"]\n").unwrap();

    for (file, expected) in [
        ("missing.toml", "couldn't read the person file missing.toml"),
        ("no-name.toml", "full_name"),
    ] {
        let ran = omnirt(
            dir.path(),
            &[
                "run",
                "mess_menu",
                "--person",
                file,
                "--grant",
                "person.full_name",
            ],
        );
        assert_eq!(ran.status.code(), Some(2));
        assert!(stdout(&ran).is_empty());
        assert!(stderr(&ran).contains(expected), "{file}: {}", stderr(&ran));
    }
}

#[test]
fn an_unknown_data_point_cant_be_granted() {
    let dir = tempfile::tempdir().unwrap();
    let ran = omnirt(dir.path(), &["run", "--grant", "person.email"]);
    assert_eq!(ran.status.code(), Some(2));
    assert!(
        stderr(&ran).contains("unknown capability `person.email`"),
        "{}",
        stderr(&ran)
    );
}

#[test]
fn invalid_input_and_output_failures_have_different_codes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("bad.omni"), "broken").unwrap();
    make_app(root, "unsupported", "wasi", "");
    make_app(root, "hello", "hello", "");
    assert_eq!(omnirt(root, &["verify", "bad.omni"]).status.code(), Some(3));
    assert_eq!(omnirt(root, &["run", "unsupported"]).status.code(), Some(3));
    assert_eq!(
        omnirt(root, &["build", "hello", "-o", "missing/out.omni"])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn run_distinguishes_limits_crashes_and_host_errors() {
    let dir = tempfile::tempdir().unwrap();
    for (name, fixture, limits, code, kind) in [
        ("memory", "memory-hog", "memory_mb = 1", 5, "memory_limit"),
        ("fuel", "spin", "fuel = 1000", 6, "fuel_limit"),
        (
            "timeout",
            "spin",
            "timeout_ms = 10\nfuel = 9000000000000",
            7,
            "time_limit",
        ),
        ("crash", "crash", "", 8, "crash"),
        ("log_limit", "log-limit", "", 9, "log_limit"),
        ("host", "person-email", ASKS_FOR_NAME, 10, "host"),
    ] {
        make_app(dir.path(), name, fixture, &format!("[limits]\n{limits}"));
        let ran = omnirt(dir.path(), &["run", name]);
        assert_eq!(ran.status.code(), Some(code), "{name}: {}", stderr(&ran));
        let (value, _) = json_result(dir.path(), &["run", "--json", name], code);
        assert_eq!(value["error"], kind);
    }
}

/// Parse the entire stream so extra lines or a second JSON object fail the test.
fn json_result(dir: &Path, args: &[&str], code: i32) -> (serde_json::Value, String) {
    let output = omnirt(dir, args);
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}: {}",
        stderr(&output)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{args:?}: {e}, stdout: {}", stdout(&output)));
    assert_eq!(value["ok"], code == 0);
    if code != 0 {
        assert_eq!(value["exit_code"], code);
        assert!(!value["message"].as_str().unwrap().is_empty());
    }
    (value, stderr(&output))
}

#[test]
fn json_run_reports_all_repeats_once_and_logs_to_stderr() {
    let dir = tempfile::tempdir().unwrap();
    make_app(
        dir.path(),
        "counter",
        "counter",
        "[capabilities]\nstorage = true\n",
    );
    let (value, logs) = json_result(
        dir.path(),
        &[
            "run", "counter", "--grant", "storage", "--repeat", "2", "--json",
        ],
        0,
    );
    assert_eq!(logs, "count: 1\ncount: 2\n");
    assert_eq!(value["name"], "counter");
    assert_eq!(value["version"], "0.1.0");
    assert_eq!(value["runs"], 2);
    assert_eq!(value["granted"], serde_json::json!(["storage"]));
    assert!(value["fuel_used"].as_u64().unwrap() > 0);
    assert!(value["elapsed_ms"].is_u64());
}

#[test]
fn json_verify_checks_a_bundle_without_running_it() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello", "hello", "");
    let built = omnirt(dir.path(), &["build", "hello"]);
    assert!(built.status.success());
    let (value, logs) = json_result(
        dir.path(),
        &["verify", "--json", "hello/hello-0.1.0.omni"],
        0,
    );
    assert!(logs.is_empty());
    assert_eq!(value["name"], "hello");
    assert_eq!(value["version"], "0.1.0");
    assert_eq!(value.get("signer"), Some(&serde_json::Value::Null));
    let digest = value["digest"].as_str().unwrap();
    assert!(stdout(&built).contains(&format!("Digest {digest}\n")));
}

#[test]
fn json_errors_keep_the_plain_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    make_app(
        dir.path(),
        "counter",
        "counter",
        "[capabilities]\nstorage = true\n",
    );
    for (args, kind) in [
        (&["run", "counter"][..], "capability_denied"),
        (&["verify", "missing.omni"], "invalid_app"),
        (&["run", "--person", "missing.toml"], "usage"),
        (&["run", "--grant", "unknown"], "usage"),
        (&["verify", "--bad-option"], "usage"),
    ] {
        let code = omnirt(dir.path(), args).status.code().unwrap();
        assert_ne!(code, 0);
        let (value, _) = json_result(dir.path(), &[args, &["--json"]].concat(), code);
        assert_eq!(value["error"], kind);
    }
}

#[test]
fn json_handles_help_quiet_and_zero_runs() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello", "hello", "");
    let (help, _) = json_result(dir.path(), &["verify", "--json", "--help"], 0);
    assert!(help["help"].as_str().unwrap().contains("Usage:"));
    let (value, logs) = json_result(
        dir.path(),
        &["run", "--quiet", "--json", "--repeat", "0", "hello"],
        0,
    );
    assert_eq!(value["runs"], 0);
    assert_eq!(value["granted"], serde_json::json!([]));
    assert!(logs.is_empty());

    // A literal path named --json must not turn an ordinary error into JSON.
    let plain = omnirt(dir.path(), &["verify", "--bad-option", "--", "--json"]);
    assert_eq!(plain.status.code(), Some(2));
    assert!(plain.stdout.is_empty());
}

#[test]
fn build_runs_the_build_command_inside_the_app_folder() {
    let dir = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_omnirt");
    let extra = format!("[build]\ncommand = ['{bin}', 'new', 'built_marker']\n");
    make_app(dir.path(), "hello_world", "hello", &extra);

    let built = omnirt(dir.path(), &["build", "hello_world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    assert!(
        dir.path()
            .join("hello_world/built_marker/app.toml")
            .is_file()
    );
    assert!(
        dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .is_file()
    );
}

#[test]
fn build_stops_when_the_build_command_fails() {
    let dir = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_omnirt");
    let extra = format!("[build]\ncommand = ['{bin}', 'verify', 'does_not_exist.omni']\n");
    make_app(dir.path(), "hello_world", "hello", &extra);

    let built = omnirt(dir.path(), &["build", "hello_world"]);
    assert_eq!(built.status.code(), Some(3), "{}", stderr(&built));
    assert!(
        stderr(&built).contains("failed with exit code"),
        "{}",
        stderr(&built)
    );
    assert!(
        !dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .exists()
    );
}

#[test]
fn build_reports_missing_program_and_no_build_skips_it() {
    let dir = tempfile::tempdir().unwrap();
    let extra = "[build]\ncommand = [\"definitely_not_a_real_program_omnirt_test\"]\n";
    make_app(dir.path(), "hello_world", "hello", extra);

    let missing = omnirt(dir.path(), &["build", "hello_world"]);
    assert_eq!(missing.status.code(), Some(1), "{}", stderr(&missing));
    assert!(
        stderr(&missing).contains("couldn't find"),
        "{}",
        stderr(&missing)
    );
    assert!(
        stderr(&missing).contains("--no-build"),
        "{}",
        stderr(&missing)
    );
    assert!(
        !dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .exists()
    );

    let skipped = omnirt(dir.path(), &["build", "--no-build", "hello_world"]);
    assert!(skipped.status.success(), "{}", stderr(&skipped));
    assert!(
        dir.path()
            .join("hello_world/hello_world-0.1.0.omni")
            .is_file()
    );
}

#[test]
fn run_and_verify_never_run_the_build_command() {
    let dir = tempfile::tempdir().unwrap();
    let extra = "[build]\ncommand = [\"definitely_not_a_real_program_omnirt_test\"]\n";
    make_app(dir.path(), "hello_world", "hello", extra);

    let built = omnirt(dir.path(), &["build", "--no-build", "hello_world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let bundle = "hello_world/hello_world-0.1.0.omni";

    for target in ["hello_world", bundle] {
        let verified = omnirt(dir.path(), &["verify", target]);
        assert!(verified.status.success(), "{target}: {}", stderr(&verified));

        let ran = omnirt(dir.path(), &["run", "--quiet", target]);
        assert!(ran.status.success(), "{target}: {}", stderr(&ran));
        assert_eq!(stdout(&ran), "Hello from OmniRuntime!\n");
    }
}

#[test]
fn keygen_sign_verify_and_run_with_trusted_keys() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello_world", "hello", "");

    // keygen requires an explicit --output path so private keys aren't dropped in app folders.
    let missing_out = omnirt(dir.path(), &["keygen"]);
    assert_eq!(
        missing_out.status.code(),
        Some(2),
        "{}",
        stderr(&missing_out)
    );

    let gen1 = omnirt(dir.path(), &["keygen", "--output", "dev.key"]);
    assert!(gen1.status.success(), "{}", stderr(&gen1));
    let dev_pub = fs::read_to_string(dir.path().join("dev.key.pub"))
        .unwrap()
        .trim()
        .to_owned();
    assert!(stdout(&gen1).contains(&dev_pub));

    let overwrite = omnirt(dir.path(), &["keygen", "--output", "dev.key"]);
    assert_eq!(overwrite.status.code(), Some(1), "{}", stderr(&overwrite));

    assert!(
        omnirt(dir.path(), &["keygen", "--output", "other.key"])
            .status
            .success()
    );
    let other_pub = fs::read_to_string(dir.path().join("other.key.pub"))
        .unwrap()
        .trim()
        .to_owned();

    let built = omnirt(dir.path(), &["build", "hello_world"]);
    assert!(built.status.success(), "{}", stderr(&built));
    let unsigned = "hello_world/hello_world-0.1.0.omni";
    let build_digest = stdout(&built)
        .lines()
        .find(|l| l.starts_with("Digest "))
        .unwrap()
        .to_owned();

    let v_unsigned = omnirt(dir.path(), &["verify", unsigned]);
    assert!(v_unsigned.status.success(), "{}", stderr(&v_unsigned));
    assert!(stdout(&v_unsigned).contains("Unsigned"));

    assert_eq!(
        omnirt(
            dir.path(),
            &["verify", "--trusted-key", "dev.key.pub", unsigned]
        )
        .status
        .code(),
        Some(3)
    );
    assert_eq!(
        omnirt(
            dir.path(),
            &["run", "--quiet", "--trusted-key", "dev.key.pub", unsigned]
        )
        .status
        .code(),
        Some(3)
    );
    assert_eq!(
        omnirt(
            dir.path(),
            &["verify", "--trusted-key", "dev.key.pub", "hello_world"]
        )
        .status
        .code(),
        Some(3)
    );

    let signed = omnirt(
        dir.path(),
        &[
            "sign",
            unsigned,
            "--key",
            "dev.key",
            "--output",
            "signed.omni",
        ],
    );
    assert!(signed.status.success(), "{}", stderr(&signed));
    assert!(stdout(&signed).contains(&build_digest));
    assert!(stdout(&signed).contains(&dev_pub));

    for cmd in ["verify", "run"] {
        let (value, logs) = json_result(
            dir.path(),
            &[cmd, "--json", "--trusted-key", "dev.key.pub", "signed.omni"],
            0,
        );
        if cmd == "verify" {
            assert_eq!(value["signer"], dev_pub);
            assert!(logs.is_empty());
        } else {
            assert_eq!(logs, "Hello from OmniRuntime!\n");
        }

        let (refused, _) = json_result(
            dir.path(),
            &[
                cmd,
                "--json",
                "--trusted-key",
                "other.key.pub",
                "signed.omni",
            ],
            3,
        );
        assert_eq!(refused["error"], "invalid_app");
    }

    for args in [
        vec!["verify", "--trusted-key", "dev.key.pub", "signed.omni"],
        vec!["verify", "--trusted-key", &dev_pub, "signed.omni"],
        vec![
            "verify",
            "--trusted-key",
            "other.key.pub",
            "--trusted-key",
            "dev.key.pub",
            "signed.omni",
        ],
    ] {
        let out = omnirt(dir.path(), &args);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(stdout(&out).contains(&format!("Signed by {dev_pub}")));
    }

    fs::write(
        dir.path().join("trusted.txt"),
        format!("# Keys\n{other_pub}\n{dev_pub}\n"),
    )
    .unwrap();
    let ran = omnirt(
        dir.path(),
        &[
            "run",
            "--quiet",
            "--trusted-key",
            "trusted.txt",
            "signed.omni",
        ],
    );
    assert!(ran.status.success(), "{}", stderr(&ran));
    assert_eq!(stdout(&ran), "Hello from OmniRuntime!\n");

    let untrusted = omnirt(
        dir.path(),
        &["run", "--trusted-key", "other.key.pub", "signed.omni"],
    );
    assert_eq!(untrusted.status.code(), Some(3));
    assert!(stderr(&untrusted).contains(&dev_pub));

    let secret_as_trusted = omnirt(
        dir.path(),
        &["verify", "--trusted-key", "dev.key", "signed.omni"],
    );
    assert_eq!(secret_as_trusted.status.code(), Some(2));
    assert!(stderr(&secret_as_trusted).contains("private key"));
}

#[test]
fn tampered_signed_bundle_is_refused_even_without_trusted_key() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello_world", "hello", "");
    assert!(
        omnirt(dir.path(), &["keygen", "--output", "dev.key"])
            .status
            .success()
    );
    assert!(
        omnirt(dir.path(), &["build", "hello_world"])
            .status
            .success()
    );
    assert!(
        omnirt(
            dir.path(),
            &[
                "sign",
                "hello_world/hello_world-0.1.0.omni",
                "--key",
                "dev.key"
            ]
        )
        .status
        .success()
    );

    let bundle_path = dir.path().join("hello_world/hello_world-0.1.0.omni");
    let mut bytes = fs::read(&bundle_path).unwrap();
    let needle = b"\"signature\":\"";
    let pos = bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap()
        + needle.len();
    bytes[pos] = if bytes[pos] == b'0' { b'1' } else { b'0' };
    fs::write(&bundle_path, bytes).unwrap();

    for cmd in ["verify", "run"] {
        let out = omnirt(dir.path(), &[cmd, "hello_world/hello_world-0.1.0.omni"]);
        assert_eq!(out.status.code(), Some(3), "{cmd}: {}", stderr(&out));
        assert!(
            stderr(&out).contains("invalid bundle signature"),
            "{cmd}: {}",
            stderr(&out)
        );
    }
}

#[test]
fn build_verify_sign_and_run_format_2_bundle() {
    let dir = tempfile::tempdir().unwrap();
    make_app(dir.path(), "hello_world", "hello", "");
    fs::create_dir(dir.path().join("hello_world/assets")).unwrap();
    fs::write(
        dir.path().join("hello_world/assets/pad.txt"),
        "omniruntime ".repeat(1024),
    )
    .unwrap();

    let built_v1 = omnirt(dir.path(), &["build", "hello_world", "-o", "v1.omni"]);
    assert!(built_v1.status.success(), "{}", stderr(&built_v1));
    let built_v2 = omnirt(
        dir.path(),
        &["build", "hello_world", "--format", "2", "-o", "v2.omni"],
    );
    assert!(built_v2.status.success(), "{}", stderr(&built_v2));

    let v1_bytes = fs::read(dir.path().join("v1.omni")).unwrap();
    let v2_bytes = fs::read(dir.path().join("v2.omni")).unwrap();
    assert_eq!(&v2_bytes[..4], &[0x28, 0xB5, 0x2F, 0xFD]);
    assert!(
        v2_bytes.len() < v1_bytes.len(),
        "v2 ({}) should be smaller than v1 ({})",
        v2_bytes.len(),
        v1_bytes.len()
    );

    let v1_verify = omnirt(dir.path(), &["verify", "v1.omni"]);
    assert!(v1_verify.status.success(), "{}", stderr(&v1_verify));
    assert!(stdout(&v1_verify).contains("Format 1\n"));

    let v2_verify = omnirt(dir.path(), &["verify", "v2.omni"]);
    assert!(v2_verify.status.success(), "{}", stderr(&v2_verify));
    assert!(stdout(&v2_verify).contains("Format 2\n"));

    let (v1_json, _) = json_result(dir.path(), &["verify", "--json", "v1.omni"], 0);
    let (v2_json, _) = json_result(dir.path(), &["verify", "--json", "v2.omni"], 0);
    assert_eq!(v1_json["format"], 1);
    assert_eq!(v2_json["format"], 2);
    assert_eq!(v1_json["digest"], v2_json["digest"]);

    // Folders do not report a bundle format.
    let dir_verify = omnirt(dir.path(), &["verify", "hello_world"]);
    assert!(dir_verify.status.success(), "{}", stderr(&dir_verify));
    assert!(!stdout(&dir_verify).contains("Format "));
    let (dir_json, _) = json_result(dir.path(), &["verify", "--json", "hello_world"], 0);
    assert_eq!(dir_json.get("format"), Some(&serde_json::Value::Null));

    // Running a format 2 bundle works.
    let ran = omnirt(dir.path(), &["run", "--quiet", "v2.omni"]);
    assert!(ran.status.success(), "{}", stderr(&ran));
    assert_eq!(stdout(&ran), "Hello from OmniRuntime!\n");

    // Signing preserves format 2 and keeps the digest identical.
    assert!(
        omnirt(dir.path(), &["keygen", "--output", "dev.key"])
            .status
            .success()
    );
    let signed = omnirt(
        dir.path(),
        &[
            "sign",
            "v2.omni",
            "--key",
            "dev.key",
            "-o",
            "v2-signed.omni",
        ],
    );
    assert!(signed.status.success(), "{}", stderr(&signed));
    assert_eq!(
        &fs::read(dir.path().join("v2-signed.omni")).unwrap()[..4],
        &[0x28, 0xB5, 0x2F, 0xFD]
    );
    let (signed_json, _) = json_result(
        dir.path(),
        &[
            "verify",
            "--json",
            "--trusted-key",
            "dev.key.pub",
            "v2-signed.omni",
        ],
        0,
    );
    assert_eq!(signed_json["format"], 2);
    assert_eq!(signed_json["digest"], v1_json["digest"]);

    // Unsupported format flag fails with usage exit code.
    let bad = omnirt(dir.path(), &["build", "hello_world", "--format", "3"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn an_app_makes_http_requests_only_to_allowed_origins() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let origin = format!("http://127.0.0.1:{port}");
    let url = format!("{origin}/hi");

    let server = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nhi-cli",
            );
        }
    });

    let u_esc: String = url.bytes().map(|b| format!("\\{b:02x}")).collect();
    let u_len = url.len();
    let wat = format!(
        r#"(module
  (import "omnirt" "log" (func $log (param i32 i32)))
  (import "omnirt" "http_request" (func $http_request (param i32 i32 i32 i32 i32 i32 i32 i32) (result i32)))
  (import "omnirt" "http_response_body" (func $http_response_body (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "GET")
  (data (i32.const 16) "{u_esc}")
  (data (i32.const 200) "denied")
  (data (i32.const 220) "other")
  (func (export "run")
    (local $code i32)
    (local $len i32)
    (local.set $code
      (call $http_request
        (i32.const 0) (i32.const 3)
        (i32.const 16) (i32.const {u_len})
        (i32.const 0) (i32.const 0)
        (i32.const 0) (i32.const 0)))
    (if (i32.eq (local.get $code) (i32.const 200))
      (then
        (local.set $len (call $http_response_body (i32.const 1024) (i32.const 256)))
        (call $log (i32.const 1024) (local.get $len))
      )
      (else
        (if (i32.eq (local.get $code) (i32.const -10))
          (then (call $log (i32.const 200) (i32.const 6))) (else (call $log (i32.const 220) (i32.const 5)))
        )
      )
    )
  )
)"#
    );

    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("net_app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(
        app_dir.join("app.toml"),
        format!(
            "manifest_version = 1\n\n[app]\nname = \"net_app\"\nversion = \"0.1.0\"\n\n[execution]\nentry = \"app.wasm\"\n\n[capabilities]\nnetwork = [\"{origin}\"]\n"
        ),
    )
    .unwrap();
    fs::write(app_dir.join("app.wasm"), wat::parse_str(&wat).unwrap()).unwrap();

    // Without --grant network -> capability denied (exit code 4).
    let no_grant = omnirt(dir.path(), &["run", "--quiet", "net_app"]);
    assert_eq!(no_grant.status.code(), Some(4), "{}", stderr(&no_grant));

    // Invalid --allow-origin with path -> usage error (exit code 2).
    let bad_origin = omnirt(
        dir.path(),
        &[
            "run",
            "--quiet",
            "--grant",
            "network",
            "--allow-origin",
            "https://example.com/path",
            "net_app",
        ],
    );
    assert_eq!(bad_origin.status.code(), Some(2), "{}", stderr(&bad_origin));

    // Loopback http:// without --allow-local-network -> origin denied (-10).
    let no_local = omnirt(
        dir.path(),
        &[
            "run",
            "--quiet",
            "--grant",
            "network",
            "--allow-origin",
            &origin,
            "net_app",
        ],
    );
    assert!(no_local.status.success(), "{}", stderr(&no_local));
    assert_eq!(stdout(&no_local), "denied\n");

    // With --grant network --allow-origin <origin> --allow-local-network -> succeeds.
    let ok = omnirt(
        dir.path(),
        &[
            "run",
            "--quiet",
            "--grant",
            "network",
            "--allow-origin",
            &origin,
            "--allow-local-network",
            "net_app",
        ],
    );
    assert!(ok.status.success(), "{}", stderr(&ok));
    assert_eq!(stdout(&ok), "hi-cli\n");

    server.join().unwrap();
}
