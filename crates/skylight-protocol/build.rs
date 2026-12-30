//! Writes the generated code and documentation of a crate to its `OUT_DIR`, where its `lib.rs` includes them as the module `_generated`.
//!
//! It is the build script of every crate that has some. `sugarplum-skylight-protocol-generator` makes them, from the definitions
//! of the messages in the folder that `SUGARPLUM_HARNESS_MIG_DEFINITIONS` names.

use std::path::PathBuf;
use std::process::ExitCode;

use sugarplum_skylight_protocol_generator::{
    DEFINITIONS, HASH, Problem, definitions_folder, files, find_root, generate,
};

/// Has Cargo compile this again, for a change to this file. The line in `main` only has it run again.
const _: Option<&str> = option_env!("SUGARPLUM_BUILD_GENERATOR_HASH");

fn main() -> ExitCode {
    fn write() -> Result<(), Vec<Problem>> {
        // Cargo sets both for every build script.
        let folder = |name| PathBuf::from(std::env::var_os(name).unwrap_or_default());
        let package = folder("CARGO_MANIFEST_DIR");
        let root = find_root(&package)?;
        let generated = generate(root, &definitions_folder()?)?;
        for path in &generated.inputs {
            println!("cargo::rerun-if-changed={}", path.display());
        }
        let home = package.strip_prefix(root).unwrap_or(&package);
        let own = files::of_crate(&generated.files, &home.to_string_lossy());
        Ok(files::write_to_out_dir(&own, &folder("OUT_DIR"))?)
    }

    println!("cargo::rerun-if-env-changed={DEFINITIONS}");
    println!("cargo::rerun-if-env-changed={HASH}");
    let Err(problems) = write() else {
        return ExitCode::SUCCESS;
    };
    for problem in problems {
        for line in problem.to_string().lines() {
            println!("cargo::error={line}");
        }
    }
    ExitCode::FAILURE
}
