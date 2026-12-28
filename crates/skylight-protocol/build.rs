//! Writes the generated code and documentation of a crate to its `OUT_DIR`, where its source files include them.
//!
//! It is the build script of every crate that has some. `scripts/generate-protocol.py` makes them, from the definitions of
//! the messages in the file that `SUGARPLUM_HARNESS_MIG_DEFINITIONS` names.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, ffi::OsStr};

const DEFINITIONS: &str = "SUGARPLUM_HARNESS_MIG_DEFINITIONS";
const GENERATOR: &str = "scripts/generate-protocol.py";
/// Lists what the output depends on, besides the definitions.
const INPUTS: &str = "scripts/protocol_inputs.py";

fn main() -> ExitCode {
    match generate() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            for line in message.lines() {
                println!("cargo::error={line}");
            }
            ExitCode::FAILURE
        }
    }
}

fn generate() -> Result<(), String> {
    println!("cargo::rerun-if-env-changed={DEFINITIONS}");
    // A hash of all inputs, because Cargo misses a change that leaves an old mtime. A build works without it. The first line
    // has this script run again. The second has it compiled again, for a change to this file.
    println!("cargo::rerun-if-env-changed=SUGARPLUM_BUILD_GENERATOR_HASH");
    let _ = option_env!("SUGARPLUM_BUILD_GENERATOR_HASH");
    let package = PathBuf::from(variable("CARGO_MANIFEST_DIR")?);
    let root = package
        .ancestors()
        .find(|folder| folder.join(GENERATOR).is_file())
        .ok_or_else(|| format!("no folder above {} has {GENERATOR}", package.display()))?;
    let definitions = env::var_os(DEFINITIONS)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| {
            format!(
                "{DEFINITIONS} does not name the definitions of the messages, which this crate is generated from: \
                 build in the development shell, with `nix develop`"
            )
        })?;
    for name in python(root, INPUTS, ["--list"])?.lines() {
        println!("cargo::rerun-if-changed={}", root.join(name).display());
    }
    println!(
        "cargo::rerun-if-changed={}",
        Path::new(&definitions).display()
    );

    let crate_folder = package
        .strip_prefix(root)
        .map_err(|error| error.to_string())?;
    let out = variable("OUT_DIR")?;
    let arguments = ["--crate".as_ref(), crate_folder, Path::new(&out)];
    python(root, GENERATOR, arguments).map(drop)
}

/// Runs a script of the repository and gives what it prints.
fn python(
    root: &Path,
    script: &str,
    arguments: impl IntoIterator<Item = impl AsRef<OsStr>>,
) -> Result<String, String> {
    let done = Command::new("python3")
        .arg("-B")
        .arg(root.join(script))
        .args(arguments)
        .output()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => {
                "there is no python3, which generates this crate: build in the development shell, with `nix develop`"
                    .to_owned()
            }
            _ => format!("can't run python3: {error}"),
        })?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    let told = String::from_utf8_lossy(&done.stderr);
    Err(
        if told.contains("SyntaxError") || told.contains("ModuleNotFoundError") {
            format!(
                "python3 is too old for {script}: build in the development shell, with `nix develop`\n{told}"
            )
        } else {
            told.into_owned()
        },
    )
}

fn variable(name: &str) -> Result<String, String> {
    env::var(name).map_err(|error| format!("{name}: {error}"))
}
