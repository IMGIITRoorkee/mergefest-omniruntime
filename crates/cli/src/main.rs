//! `openrt`: create, build, run and check OpenRuntime apps.
//!
//! The commands only read arguments and print results. The work is done by the library
//! crates.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use openrt_bundle::Bundle;
use openrt_host::Storage;
use openrt_manifest::Capability;
use openrt_runtime::{App, RunError, RunOptions, Runtime};

mod template;

#[derive(Parser)]
#[command(
    name = "openrt",
    version,
    about = "Create, build, run and check OpenRuntime apps"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new Rust app in a new folder.
    New {
        /// The app's name: lowercase letters, digits and hyphens.
        name: String,
    },
    /// Check an app folder and pack it into a .ort bundle.
    Build {
        /// The app folder, with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Where to write the bundle. Defaults to NAME-VERSION.ort in the app folder.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Run an app from a .ort bundle or an app folder.
    Run {
        /// A .ort bundle, or an app folder with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
        /// Allow a capability the app asks for, e.g. `--grant storage`.
        #[arg(long = "grant", value_name = "CAPABILITY")]
        grants: Vec<Capability>,
        /// Run the app this many times. Each run starts with fresh memory; only storage
        /// is kept between runs.
        #[arg(long, default_value_t = 1)]
        repeat: u32,
        /// Don't print the summary after running.
        #[arg(short, long)]
        quiet: bool,
    },
    /// Check a .ort bundle or an app folder without running it.
    Verify {
        /// A .ort bundle, or an app folder with app.toml in it.
        #[arg(default_value = ".")]
        app: PathBuf,
    },
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::New { name } => new(&name),
        Command::Build { app, output } => build(&app, output),
        Command::Run {
            app,
            grants,
            repeat,
            quiet,
        } => run(&app, grants, repeat, quiet),
        Command::Verify { app } => verify(&app),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn new(name: &str) -> Result<()> {
    openrt_manifest::check_name(name).map_err(anyhow::Error::msg)?;
    template::create(Path::new(name), name)?;
    println!("Created {name}. Next:");
    println!("  cd {name}");
    println!("  cargo build --target wasm32-unknown-unknown --release");
    println!("  openrt run");
    Ok(())
}

/// Reads an app from a bundle or a folder, then loads it. A folder goes through the same
/// checks as a bundle.
fn open(path: &Path) -> Result<(Bundle, App)> {
    let bundle = if path.is_dir() {
        Bundle::from_dir(path)
            .with_context(|| format!("couldn't read the app in {}", path.display()))?
    } else {
        Bundle::read_path(path).with_context(|| format!("couldn't read {}", path.display()))?
    };
    let app = Runtime::new()?
        .load(&bundle)
        .context("the app can't be loaded")?;
    Ok((bundle, app))
}

fn build(dir: &Path, output: Option<PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        bail!("{} is not an app folder", dir.display());
    }
    // Loading the app first means a bundle that can't run is never written.
    let (bundle, _) = open(dir)?;
    let output = output.unwrap_or_else(|| dir.join(bundle.file_name()));
    bundle.write_to_path(&output)?;
    println!("Built {}", output.display());
    println!("Digest {}", bundle.digest());
    Ok(())
}

fn run(path: &Path, grants: Vec<Capability>, repeat: u32, quiet: bool) -> Result<()> {
    let (_, app) = open(path)?;
    let allowed: BTreeSet<Capability> = grants.into_iter().collect();
    // One storage for every run, so the app can keep data from one run to the next.
    let storage = Storage::new();

    let mut fuel = 0;
    let mut elapsed = Duration::ZERO;
    let mut granted = None;
    for _ in 0..repeat {
        let options = RunOptions {
            allowed: allowed.clone(),
            storage: storage.clone(),
            log: Arc::new(|line: &str| println!("{line}")),
        };
        let report = match app.run(options) {
            Ok(report) => report,
            Err(RunError::CapabilityDenied(denied)) => {
                let capability = denied.capability;
                if app.manifest().capabilities.contains(&capability) {
                    bail!("{denied}\nIf you trust this app, allow it with --grant {capability}");
                }
                bail!(
                    "{denied}\nThe app doesn't ask for it: add `{capability} = true` under [capabilities] in app.toml"
                );
            }
            Err(err) => return Err(err.into()),
        };
        fuel += report.fuel_used;
        elapsed += report.elapsed;
        granted = Some(report.granted);
    }

    if let Some(granted) = granted.filter(|_| !quiet) {
        let manifest = app.manifest();
        eprintln!(
            "\n{} {} finished in {} ms, using {fuel} fuel. Granted: {granted}.",
            manifest.name,
            manifest.version,
            elapsed.as_millis(),
        );
    }
    Ok(())
}

fn verify(path: &Path) -> Result<()> {
    let (bundle, app) = open(path)?;
    let manifest = app.manifest();
    println!("{} {} is ok", manifest.name, manifest.version);
    println!("Digest {}", bundle.digest());
    Ok(())
}
