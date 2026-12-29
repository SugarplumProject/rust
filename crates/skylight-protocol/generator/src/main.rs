//! Writes the generated code of all crates for a reader, or checks that nothing is left over.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, ensure};
use clap::Parser;
use sugarplum_skylight_protocol_generator::{
    Generated, Problem, definitions_folder, files, find_root, generate,
};

/// Generates the declarations of WindowServer's messages and their documentation.
///
/// The definitions are in the folder that SUGARPLUM_HARNESS_MIG_DEFINITIONS names, and the settings in
/// crates/skylight-protocol/generate.toml of the repository that this runs in. A build has the same files in OUT_DIR.
#[derive(Debug, Parser)]
struct Options {
    #[command(flatten)]
    mode: Mode,
    /// Formats the files for a reader.
    #[arg(long, requires = "all")]
    format: bool,
}

#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
struct Mode {
    /// Writes the files of every crate to a folder, each where it would be in the repository.
    #[arg(long, value_name = "FOLDER")]
    all: Option<PathBuf>,
    /// Writes nothing. It fails if nothing needs a setting, if a text of the definitions is in no documentation, if no source file
    /// includes a generated file, or if Git has one.
    #[arg(long)]
    check: bool,
}

fn main() -> anyhow::Result<ExitCode> {
    /// Formats the files. A build does without it.
    fn rustfmt(root: &Path, files: &BTreeMap<String, String>, out: &Path) -> anyhow::Result<()> {
        let manifest = std::fs::read_to_string(root.join("Cargo.toml")).context("no Cargo.toml")?;
        let manifest: toml::Table = toml::from_str(&manifest).context("Cargo.toml")?;
        let package = manifest.get("workspace").and_then(|all| all.get("package"));
        let edition = package.and_then(|package| package.get("edition")?.as_str());
        let edition = edition.context("Cargo.toml has no edition for the workspace")?;
        let files = files.keys().filter(|path| path.ends_with(".rs"));
        let done = Command::new("rustfmt")
            .args(["--edition", edition])
            .args(files.map(|path| out.join(path)))
            .status()
            .context("can't run rustfmt")?;
        ensure!(done.success(), "rustfmt failed");
        Ok(())
    }

    let Options { mode, format } = Options::parse();
    let folder = std::env::current_dir().context("this folder can't be read")?;
    let root = find_root(&folder)?;
    let generated = definitions_folder()
        .map_err(Vec::from)
        .and_then(|definitions| generate(root, &definitions));
    let Generated {
        files, left_over, ..
    } = match generated {
        Ok(generated) => generated,
        Err(problems) => {
            show(&problems);
            return Ok(ExitCode::FAILURE);
        }
    };
    if let Some(out) = mode.all {
        let texts = files.iter();
        files::write(texts.map(|(path, text)| (&**path, &**text)), &out)?;
        if format {
            rustfmt(root, &files, &out)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    show(&left_over);
    let mut wrong = files::not_included(root, &files)?;
    wrong.extend(files::committed(root)?);
    for line in &wrong {
        eprintln!("{line}");
    }
    let number = left_over.len() + wrong.len();
    eprintln!("{} generated files, {number} problems", files.len());
    Ok(if number == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn show(problems: &[Problem]) {
    for problem in problems {
        eprintln!("error: {problem}");
    }
}
