//! `omnirt`: create, build, run and check OmniRuntime apps.
//!
//! The commands only read arguments and print results. The work is done by the library
//! crates.

use std::collections::BTreeSet;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow};
use clap::{Parser, Subcommand};
use omnirt_bundle::{Bundle, BundleFormat, PublicKey, SigningKey, parse_trusted_keys};
use omnirt_host::{ExecutionContext, HostError, MAX_INPUT_BYTES, Storage};
use omnirt_manifest::{Capability, Manifest};
use omnirt_runtime::{App, LimitExceeded, RunError, RunOptions, Runtime};
use serde_json::json;

mod person;
mod template;

use person::TestPerson;

#[derive(Parser)]
#[command(
    name = "omnirt",
    version,
    about = "Create, build, run and check OmniRuntime apps"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new Rust app in a new folder.
    New {
        /// The app's name: lowercase letters, digits and underscores, such as `mess_menu`.
        name: String,
    },
    /// Check an app folder and pack it into a .omni bundle.
    Build {
        /// The app folder, with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Where to write the bundle. Defaults to NAME-VERSION.omni in the app folder.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Skip the `[build]` command in app.toml and bundle existing files as-is.
        #[arg(long)]
        no_build: bool,
        /// Bundle format version: 1 (uncompressed tar) or 2 (zstd-compressed tar).
        #[arg(long, default_value_t = BundleFormat::V1)]
        format: BundleFormat,
    },
    /// Generate an Ed25519 key pair for signing and verifying bundles.
    Keygen {
        /// Where to write the private key (choose a path outside your app folder). The
        /// public key is written alongside it with a `.pub` suffix (for example,
        /// `release.key` and `release.key.pub`).
        #[arg(short, long, value_name = "FILE")]
        output: PathBuf,
    },
    /// Sign a .omni bundle with an Ed25519 private key.
    Sign {
        /// The .omni bundle to sign.
        bundle: PathBuf,
        /// The private signing key file created by `omnirt keygen`.
        #[arg(short, long, value_name = "FILE")]
        key: PathBuf,
        /// Where to write the signed bundle. Defaults to overwriting the input bundle.
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
    /// Run an app from a .omni bundle or an app folder.
    Run {
        /// A .omni bundle, or an app folder with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Allow a capability the app asks for, e.g. `--grant storage` or
        /// `--grant person.full_name`.
        #[arg(long = "grant", value_name = "CAPABILITY")]
        grants: Vec<Capability>,
        /// Root directory for persistent app storage, relative to the working directory.
        #[arg(long, value_name = "DIR", default_value = ".omnirt/storage")]
        data_dir: PathBuf,
        /// Run the app as the person in this file, for testing.
        #[arg(long, value_name = "FILE", conflicts_with = "as_person")]
        person: Option<PathBuf>,
        /// Run the app as a ready-made test person.
        #[arg(long = "as", value_name = "PERSON")]
        as_person: Option<TestPerson>,
        /// Give the app this file as its input, or `-` for standard input. At most 1 MiB.
        #[arg(long, value_name = "FILE")]
        input: Option<PathBuf>,
        /// Require the bundle to be signed by this public key (`ed25519:...`) or a key in
        /// this file. May be passed more than once.
        #[arg(long = "trusted-key", value_name = "KEY_OR_FILE")]
        trusted_keys: Vec<String>,
        /// Run the app this many times. Each run starts with fresh memory; only storage
        /// is kept between runs.
        #[arg(long, default_value_t = 1)]
        repeat: u32,
        /// Don't print the summary after running.
        #[arg(short, long)]
        quiet: bool,
        /// Write one JSON result to stdout and send app logs to stderr.
        #[arg(long)]
        json: bool,
    },
    /// Check a .omni bundle or an app folder without running it.
    Verify {
        /// A .omni bundle, or an app folder with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Require the bundle to be signed by this public key (`ed25519:...`) or a key in
        /// this file. May be passed more than once.
        #[arg(long = "trusted-key", value_name = "KEY_OR_FILE")]
        trusted_keys: Vec<String>,
        /// Write one JSON result to stdout.
        #[arg(long)]
        json: bool,
    },
}

// Keep these in sync with docs/getting-started.md. Clap also uses 2 for usage errors.
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Failure {
    Other = 1,
    Usage = 2,
    InvalidApp = 3,
    CapabilityDenied = 4,
    MemoryLimit = 5,
    FuelLimit = 6,
    TimeLimit = 7,
    Crash = 8,
    LogLimit = 9,
    Host = 10,
}

type Result<T> = std::result::Result<T, (Failure, anyhow::Error)>;

fn failure(kind: Failure, err: anyhow::Error, json: bool) -> ExitCode {
    let code = kind as u8;
    if json {
        // Some wrappers already include their source in their Display text.
        let mut message = err.to_string();
        for cause in err.chain().skip(1) {
            let detail = cause.to_string();
            if !message.ends_with(&detail) {
                message.push_str(": ");
                message.push_str(&detail);
            }
        }
        let result = json!({
            "ok": false,
            "exit_code": code,
            "error": kind,
            "message": message,
        });
        println!("{result}");
    } else {
        eprintln!("error: {err:#}");
    }
    ExitCode::from(code)
}

// Clap can reject an argument before it gives us a parsed command. Honour --json
// on those paths too, but never mistake a path after `--` for a flag.
fn parse_error(err: clap::Error) -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if !matches!(
        args.next().as_deref().and_then(|s| s.to_str()),
        Some("run" | "verify")
    ) || !args
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--json")
    {
        err.exit();
    }
    if err.exit_code() == 0 {
        println!("{}", json!({"ok": true, "help": err.to_string()}));
        return ExitCode::SUCCESS;
    }
    // Clap's first line already includes the cause. Keep the help text for the terminal.
    let rendered = err.to_string();
    let first = rendered.lines().next().unwrap_or_default();
    let message = first.strip_prefix("error: ").unwrap_or(first);
    failure(Failure::Usage, anyhow!("{message}"), true)
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => return parse_error(err),
    };
    let (json, result) = match cli.command {
        Command::New { name } => (false, new(&name)),
        Command::Build {
            app,
            output,
            no_build,
            format,
        } => (false, build(&app, output, no_build, format)),
        Command::Keygen { output } => (false, keygen(&output)),
        Command::Sign {
            bundle,
            key,
            output,
        } => (false, sign(&bundle, &key, output)),
        Command::Run {
            app,
            grants,
            data_dir,
            person,
            as_person,
            input,
            trusted_keys,
            repeat,
            quiet,
            json,
        } => (
            json,
            context(person.as_deref(), as_person).and_then(|context| {
                run(
                    &app,
                    RunArgs {
                        grants,
                        data_dir,
                        context,
                        input,
                        trusted_keys,
                        repeat,
                        quiet,
                        json,
                    },
                )
            }),
        ),
        Command::Verify {
            app,
            trusted_keys,
            json,
        } => (json, verify(&app, &trusted_keys, json)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err((kind, err)) => failure(kind, err, json),
    }
}

fn new(name: &str) -> Result<()> {
    omnirt_manifest::check_name(name).map_err(|msg| (Failure::Usage, anyhow::Error::msg(msg)))?;
    template::create(Path::new(name), name).map_err(|err| (Failure::Other, err))?;
    println!("Created {name}. Next:");
    println!("  cd {name}");
    println!("  omnirt build");
    println!("  omnirt run");
    Ok(())
}

/// Reads an app from a bundle or a folder, then loads it. A folder goes through the same
/// checks as a bundle.
fn open(path: &Path) -> Result<(Bundle, App)> {
    let bundle = if path.is_dir() {
        Bundle::from_dir(path)
            .with_context(|| format!("couldn't read the app in {}", path.display()))
    } else {
        Bundle::read_path(path).with_context(|| format!("couldn't read {}", path.display()))
    }
    .map_err(|err| (Failure::InvalidApp, err))?;
    let app = Runtime::new()
        .map_err(|err| (Failure::Other, err.into()))?
        .load(&bundle)
        .context("the app can't be loaded")
        .map_err(|err| (Failure::InvalidApp, err))?;
    Ok((bundle, app))
}

fn run_build_command(dir: &Path, command: &[String]) -> Result<()> {
    let Some((program, args)) = command.split_first() else {
        return Err((
            Failure::InvalidApp,
            anyhow!("app.toml: `build.command` must not be empty"),
        ));
    };
    eprintln!("Running {}", command.join(" "));
    let status = std::process::Command::new(program)
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|err| {
            let msg = match err.kind() {
                std::io::ErrorKind::NotFound => anyhow!(
                    "couldn't find `{program}` to run the build command: make sure it is installed and on your PATH, or skip it with --no-build"
                ),
                _ => anyhow!("couldn't start build command `{program}`: {err}"),
            };
            (Failure::Other, msg)
        })?;
    if !status.success() {
        let msg = match status.code() {
            Some(code) => anyhow!(
                "build command `{}` failed with exit code {code}; fix the build error above or skip it with --no-build",
                command.join(" ")
            ),
            None => anyhow!(
                "build command `{}` was terminated by a signal",
                command.join(" ")
            ),
        };
        return Err((Failure::InvalidApp, msg));
    }
    Ok(())
}

fn build(dir: &Path, output: Option<PathBuf>, no_build: bool, format: BundleFormat) -> Result<()> {
    if !dir.is_dir() {
        return Err((
            Failure::InvalidApp,
            anyhow!("{} is not an app folder", dir.display()),
        ));
    }
    if !no_build {
        let manifest = Manifest::from_path(dir.join("app.toml"))
            .with_context(|| format!("couldn't read the app in {}", dir.display()))
            .map_err(|err| (Failure::InvalidApp, err))?;
        if let Some(build_cfg) = &manifest.build {
            run_build_command(dir, &build_cfg.command)?;
        }
    }
    // Loading the app first means a bundle that can't run is never written.
    let (bundle, _) = open(dir)?;
    let output = output.unwrap_or_else(|| dir.join(bundle.file_name()));
    bundle
        .write_to_path_with_format(&output, format)
        .map_err(|err| (Failure::Other, err.into()))?;
    println!("Built {}", output.display());
    println!("Digest {}", bundle.digest());
    Ok(())
}

fn keygen(output: &Path) -> Result<()> {
    let mut pub_os = output.as_os_str().to_os_string();
    pub_os.push(".pub");
    let pub_path = PathBuf::from(pub_os);
    if output.exists() {
        return Err((
            Failure::Other,
            anyhow!(
                "{} already exists; refusing to overwrite an existing key",
                output.display()
            ),
        ));
    }
    if pub_path.exists() {
        return Err((
            Failure::Other,
            anyhow!(
                "{} already exists; refusing to overwrite an existing public key",
                pub_path.display()
            ),
        ));
    }
    let key = SigningKey::generate();
    key.write_to_path(output)
        .with_context(|| format!("couldn't write private key to {}", output.display()))
        .map_err(|err| (Failure::Other, err))?;
    key.public_key()
        .write_to_path(&pub_path)
        .with_context(|| format!("couldn't write public key to {}", pub_path.display()))
        .map_err(|err| (Failure::Other, err))?;
    println!(
        "Wrote private key to {} (keep this secret)",
        output.display()
    );
    println!("Wrote public key to {}", pub_path.display());
    println!("Public key {}", key.public_key());
    Ok(())
}

fn sign(bundle_path: &Path, key_path: &Path, output: Option<PathBuf>) -> Result<()> {
    if bundle_path.is_dir() {
        return Err((
            Failure::InvalidApp,
            anyhow!(
                "{} is a folder, not a .omni bundle: run `omnirt build` first",
                bundle_path.display()
            ),
        ));
    }
    let bundle = Bundle::read_path(bundle_path)
        .with_context(|| format!("couldn't read {}", bundle_path.display()))
        .map_err(|err| (Failure::InvalidApp, err))?;
    let key = SigningKey::read_path(key_path)
        .with_context(|| format!("couldn't read signing key {}", key_path.display()))
        .map_err(|err| (Failure::Usage, err))?;
    let format = bundle.format().unwrap_or(BundleFormat::V1);
    let signed = bundle.sign(&key);
    let dest = output.as_deref().unwrap_or(bundle_path);
    if output.is_none() {
        let parent = match dest.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let mut tmp = tempfile::NamedTempFile::new_in(parent)
            .with_context(|| format!("couldn't create temporary file in {}", parent.display()))
            .map_err(|err| (Failure::Other, err))?;
        let bytes = signed
            .to_bytes_with_format(format)
            .with_context(|| format!("couldn't encode signed bundle for {}", dest.display()))
            .map_err(|err| (Failure::Other, err))?;
        std::io::Write::write_all(&mut tmp, &bytes)
            .with_context(|| format!("couldn't write signed bundle to {}", dest.display()))
            .map_err(|err| (Failure::Other, err))?;
        tmp.as_file()
            .sync_all()
            .with_context(|| format!("couldn't flush signed bundle to {}", dest.display()))
            .map_err(|err| (Failure::Other, err))?;
        let permissions = std::fs::metadata(bundle_path)
            .with_context(|| format!("couldn't read permissions of {}", bundle_path.display()))
            .map_err(|err| (Failure::Other, err))?
            .permissions();
        std::fs::set_permissions(tmp.path(), permissions)
            .with_context(|| format!("couldn't preserve permissions for {}", dest.display()))
            .map_err(|err| (Failure::Other, err))?;
        tmp.persist(dest)
            .map_err(|err| err.error)
            .with_context(|| format!("couldn't replace {}", dest.display()))
            .map_err(|err| (Failure::Other, err))?;
    } else {
        signed
            .write_to_path_with_format(dest, format)
            .with_context(|| format!("couldn't write signed bundle to {}", dest.display()))
            .map_err(|err| (Failure::Other, err))?;
    }
    println!("Signed {}", dest.display());
    println!("Digest {}", signed.digest());
    println!("Signed by {}", key.public_key());
    Ok(())
}

fn load_trusted_keys(specs: &[String]) -> Result<BTreeSet<PublicKey>> {
    let mut trusted = BTreeSet::new();
    for spec in specs {
        let keys = parse_trusted_keys(spec)
            .with_context(|| format!("invalid --trusted-key `{spec}`"))
            .map_err(|err| (Failure::Usage, err))?;
        trusted.extend(keys);
    }
    Ok(trusted)
}

fn check_trusted_signer(path: &Path, bundle: &Bundle, trusted: &BTreeSet<PublicKey>) -> Result<()> {
    if trusted.is_empty() {
        return Ok(());
    }
    match bundle.signer() {
        None => Err((
            Failure::InvalidApp,
            anyhow!(
                "{} is not signed, and --trusted-key was given",
                path.display()
            ),
        )),
        Some(signer) if !trusted.contains(&signer) => Err((
            Failure::InvalidApp,
            anyhow!(
                "{} is signed by {signer}, which is not in the trusted keys",
                path.display()
            ),
        )),
        Some(_) => Ok(()),
    }
}

/// The execution context from `--person` or `--as`: who the app runs as.
fn context(file: Option<&Path>, test_person: Option<TestPerson>) -> Result<ExecutionContext> {
    Ok(match (file, test_person) {
        (Some(file), _) => ExecutionContext::for_person(
            person::from_path(file).map_err(|err| (Failure::Usage, err))?,
        ),
        (None, Some(test_person)) => ExecutionContext::for_person(test_person.person()),
        (None, None) => ExecutionContext::default(),
    })
}

/// The input from `--input`. Stops reading once it's over the limit, so a huge file or an
/// endless pipe is refused straight away.
fn read_input(path: &Path) -> Result<Vec<u8>> {
    let read = |from: &mut dyn Read| {
        let mut bytes = Vec::new();
        from.take(MAX_INPUT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    };
    let bytes = if path == Path::new("-") {
        read(&mut std::io::stdin().lock()).context("couldn't read the input from standard input")
    } else {
        std::fs::File::open(path)
            .and_then(|mut file| read(&mut file))
            .with_context(|| format!("couldn't read the input file {}", path.display()))
    }
    .map_err(|err| (Failure::Usage, err))?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err((
            Failure::Usage,
            anyhow!("the input is too big: a run may be given at most {MAX_INPUT_BYTES} bytes"),
        ));
    }
    Ok(bytes)
}

/// Writes an app's output to stdout exactly as it is. A terminal also gets a line break, so
/// the prompt doesn't end up on the same line.
fn print_output(output: &[u8]) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(output)
        .and_then(|()| {
            if stdout.is_terminal() && !output.ends_with(b"\n") {
                stdout.write_all(b"\n")?;
            }
            stdout.flush()
        })
        .context("couldn't write the app's output")
        .map_err(|err| (Failure::Other, err))
}

struct RunArgs {
    grants: Vec<Capability>,
    data_dir: PathBuf,
    context: ExecutionContext,
    input: Option<PathBuf>,
    trusted_keys: Vec<String>,
    repeat: u32,
    quiet: bool,
    json: bool,
}

fn run(path: &Path, args: RunArgs) -> Result<()> {
    let RunArgs {
        grants,
        data_dir,
        context,
        input,
        trusted_keys: trusted_specs,
        repeat,
        quiet,
        json,
    } = args;
    let trusted = load_trusted_keys(&trusted_specs)?;
    if !trusted.is_empty() && path.is_dir() {
        return Err((
            Failure::InvalidApp,
            anyhow!(
                "{} is an app folder, not a signed .omni bundle; pack and sign it first or omit --trusted-key",
                path.display()
            ),
        ));
    }
    let (bundle, app) = open(path)?;
    check_trusted_signer(path, &bundle, &trusted)?;
    let allowed: BTreeSet<Capability> = grants.into_iter().collect();
    if context.person.is_none() && allowed.iter().any(|c| c.is_data_point()) {
        eprintln!(
            "note: a data point was granted, but there is no person to read it from, so the app gets nothing. Add --person FILE or --as student."
        );
    }
    let input = input.as_deref().map(read_input).transpose()?;
    let storage = Storage::on_disk(data_dir);

    let mut fuel = 0;
    let mut elapsed = Duration::ZERO;
    // Unlike fuel and time, memory is not added up over runs: each run starts fresh.
    let mut peak_memory = 0;
    let mut granted = None;
    let mut output = None;
    for _ in 0..repeat {
        let options = RunOptions {
            allowed: allowed.clone(),
            storage: storage.clone(),
            context: context.clone(),
            input: input.clone(),
            log: Arc::new(move |line: &str| {
                if json {
                    eprintln!("{line}");
                } else {
                    println!("{line}");
                }
            }),
            ..RunOptions::default()
        };
        let report = app.run(options).map_err(|err| run_failure(err, &app))?;
        fuel += report.fuel_used;
        elapsed += report.elapsed;
        peak_memory = peak_memory.max(report.peak_memory_bytes);
        granted = Some(report.granted);
        output = report.output;
        if let Some(output) = output.as_deref().filter(|_| !json) {
            print_output(output)?;
        }
    }

    let manifest = app.manifest();
    let memory_limit = app.limits().memory_bytes;
    if json {
        let granted = granted.unwrap_or_default();
        let capabilities: Vec<_> = manifest
            .capabilities
            .iter()
            .filter(|&&c| granted.allows(c))
            .map(|c| c.name())
            .collect();
        let text = output.as_deref().map(std::str::from_utf8);
        let mut result = json!({
            "ok": true,
            "name": manifest.name,
            "version": manifest.version.to_string(),
            "runs": repeat,
            "fuel_used": fuel,
            "elapsed_ms": elapsed.as_millis(),
            "peak_memory_bytes": peak_memory,
            "memory_limit_bytes": memory_limit,
            "granted": capabilities,
            "output": text.and_then(|text| text.ok()),
        });
        // JSON text can't hold every byte, so an output that isn't UTF-8 is given in hex.
        if let (Some(Err(_)), Some(bytes)) = (text, &output) {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            result["output_hex"] = json!(hex);
        }
        println!("{result}");
    } else if let Some(granted) = granted.filter(|_| !quiet) {
        let person = context
            .person
            .as_ref()
            .map(|p| format!(" Ran as {} (test person).", p.full_name))
            .unwrap_or_default();
        let mib = omnirt_runtime::mib;
        eprintln!(
            "\n{} {} finished in {} ms, using {fuel} fuel and peak memory {:.1} of {:.0} MiB. Granted: {granted}.{person}",
            manifest.name,
            manifest.version,
            elapsed.as_millis(),
            mib(peak_memory),
            mib(memory_limit),
        );
    }
    Ok(())
}

fn run_failure(err: RunError, app: &App) -> (Failure, anyhow::Error) {
    let kind = match &err {
        RunError::CapabilityDenied(denied) => {
            let capability = denied.capability;
            let hint = if app.manifest().capabilities.contains(&capability) {
                format!("If you trust this app, allow it with --grant {capability}")
            } else {
                format!(
                    "The app doesn't ask for it: add `{}` under [capabilities] in app.toml",
                    capability.how_to_ask()
                )
            };
            return (Failure::CapabilityDenied, anyhow!("{denied}\n{hint}"));
        }
        RunError::Limit(LimitExceeded::Memory { .. }) => Failure::MemoryLimit,
        RunError::Limit(LimitExceeded::Fuel { .. }) => Failure::FuelLimit,
        RunError::Limit(LimitExceeded::Timeout { .. }) => Failure::TimeLimit,
        RunError::Crashed(_) => Failure::Crash,
        RunError::Host(HostError::LogLimit) => Failure::LogLimit,
        RunError::Host(_) => Failure::Host,
    };
    (kind, err.into())
}

fn verify(path: &Path, trusted_specs: &[String], json: bool) -> Result<()> {
    let trusted = load_trusted_keys(trusted_specs)?;
    if !trusted.is_empty() && path.is_dir() {
        return Err((
            Failure::InvalidApp,
            anyhow!(
                "{} is an app folder, not a signed .omni bundle; pack and sign it first or omit --trusted-key",
                path.display()
            ),
        ));
    }
    let (bundle, app) = open(path)?;
    check_trusted_signer(path, &bundle, &trusted)?;
    let manifest = app.manifest();
    if json {
        let result = json!({
            "ok": true,
            "name": manifest.name,
            "version": manifest.version.to_string(),
            "format": bundle.format().map(BundleFormat::version),
            "digest": bundle.digest().to_string(),
            "signer": bundle.signer().map(|key| key.to_string()),
        });
        println!("{result}");
    } else {
        println!("{} {} is ok", manifest.name, manifest.version);
        if let Some(format) = bundle.format() {
            println!("Format {format}");
        }
        println!("Digest {}", bundle.digest());
        match bundle.signer() {
            Some(signer) => println!("Signed by {signer}"),
            None => println!("Unsigned"),
        }
    }
    Ok(())
}
