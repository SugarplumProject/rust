//! Writes the generated code and documentation of a crate to its `OUT_DIR`, where its source files include them.
//!
//! It is the build script of every crate that has some. `scripts/generate-protocol.py` makes them, from the definitions of
//! the messages in the file that `SUGARPLUM_HARNESS_MIG_DEFINITIONS` names.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const DEFINITIONS: &str = "SUGARPLUM_HARNESS_MIG_DEFINITIONS";
const GENERATOR: &str = "scripts/generate-protocol.py";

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
    /// What the output depends on, besides the definitions: the generator, its settings, and the manifests, because the
    /// documentation of a crate can only link to the crates that it depends on.
    fn inputs(root: &Path) -> std::io::Result<Vec<PathBuf>> {
        let mut inputs = vec![
            root.join(GENERATOR),
            root.join("crates/skylight-protocol/generate.toml"),
        ];
        for entry in fs::read_dir(root.join("scripts"))? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with("protocol_") {
                inputs.push(entry.path());
            }
        }
        for folder in ["crates", "crates/skylight-protocol"] {
            for entry in fs::read_dir(root.join(folder))? {
                let manifest = entry?.path().join("Cargo.toml");
                if manifest.is_file() {
                    inputs.push(manifest);
                }
            }
        }
        Ok(inputs)
    }

    println!("cargo::rerun-if-env-changed={DEFINITIONS}");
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
    for path in inputs(root).map_err(|error| format!("can't read {}: {error}", root.display()))? {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    println!(
        "cargo::rerun-if-changed={}",
        Path::new(&definitions).display()
    );

    let crate_folder = package
        .strip_prefix(root)
        .map_err(|error| error.to_string())?;
    let done = Command::new("python3")
        .arg("-B")
        .arg(root.join(GENERATOR))
        .arg("--crate")
        .args([crate_folder, Path::new(&variable("OUT_DIR")?)])
        .output()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => {
                "there is no python3, which generates this crate: build in the development shell, with `nix develop`"
                    .to_owned()
            }
            _ => format!("can't run python3: {error}"),
        })?;
    if done.status.success() {
        return Ok(());
    }
    let told = String::from_utf8_lossy(&done.stderr);
    Err(
        if told.contains("SyntaxError") || told.contains("ModuleNotFoundError") {
            format!(
                "python3 is too old for {GENERATOR}: build in the development shell, with `nix develop`\n{told}"
            )
        } else {
            told.into_owned()
        },
    )
}

fn variable(name: &str) -> Result<String, String> {
    env::var(name).map_err(|error| format!("{name}: {error}"))
}
