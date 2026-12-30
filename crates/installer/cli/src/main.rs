//! `sugarplum`, which sets up Sugarplum on Linux, updates it and removes it.

#![forbid(unsafe_code)]

mod extract;
mod internal;
mod terminal;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Context;
use clap::{Parser, Subcommand};
use directories::BaseDirs;
use signal_hook::consts::SIGINT;
use sugarplum_installer_setup::{Front, Machine, SetupOptions, Unfinished, User};

use crate::terminal::Terminal;

/// Like other programs that end on Ctrl-C.
const INTERRUPTED: u8 = 130;

/// Runs the macOS desktop on Linux
#[derive(Parser)]
#[command(name = "sugarplum", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(flatten)]
    Desktop(Desktop),
    Extract(extract::Arguments),
    #[command(subcommand, hide = true)]
    Internal(internal::Command),
}

/// What people use.
#[derive(Subcommand)]
enum Desktop {
    /// Set up Sugarplum, or repair it
    Setup {
        /// The macOS Big Sur 11.7.11 installer: InstallAssistant.pkg, or a USB stick or image made with it
        installer: Option<PathBuf>,
        /// Read the decryption key from a file (- for standard input). Without this, SUGARPLUM_SETUP_DSMOS_KEY can have it
        #[arg(long, value_name = "PATH")]
        dsmos_key_file: Option<PathBuf>,
    },
    /// Switch to the version that apt has installed
    Update {
        /// Install the development version in this folder instead. A script in it runs as root
        #[arg(long, value_name = "FOLDER", hide = true)]
        from: Option<PathBuf>,
    },
    /// Go back to the version before the last update
    Rollback {
        /// Don't ask
        #[arg(long, short)]
        yes: bool,
    },
    /// Check Sugarplum, and say how to fix what is wrong
    Doctor,
    /// Remove Sugarplum, but not the files that you made in it
    Uninstall {
        /// Don't ask
        #[arg(long, short)]
        yes: bool,
    },
}

fn main() -> anyhow::Result<ExitCode> {
    match Cli::parse().command {
        Command::Desktop(command) => run_command(command),
        Command::Extract(arguments) => extract::run(&arguments).map(|()| ExitCode::SUCCESS),
        Command::Internal(command) => internal::run_command(&command),
    }
}

fn run_command(command: Desktop) -> anyhow::Result<ExitCode> {
    let user = BaseDirs::new().map(|dirs| User {
        home: dirs.home_dir().to_owned(),
        data_dir: dirs.data_local_dir().to_owned(),
    });
    let machine = Machine::this(user).context("could not find this program")?;
    let interrupted = Arc::new(AtomicBool::new(false));
    // The second Ctrl-C ends the program at once, in case the first does not.
    signal_hook::flag::register_conditional_shutdown(
        SIGINT,
        INTERRUPTED.into(),
        Arc::clone(&interrupted),
    )
    .and_then(|_| signal_hook::flag::register(SIGINT, Arc::clone(&interrupted)))
    .context("could not handle signals")?;
    let front = Front {
        machine: &machine,
        face: &Terminal::new(),
        interrupted: &interrupted,
    };
    let result = match command {
        Desktop::Setup {
            installer,
            dsmos_key_file: key_file,
        } => sugarplum_installer_setup::setup(
            front,
            SetupOptions {
                installer,
                key_file,
            },
        ),
        Desktop::Update { from } => sugarplum_installer_setup::update(front, from.as_deref()),
        Desktop::Rollback { yes } => sugarplum_installer_setup::rollback(front, yes),
        Desktop::Uninstall { yes } => sugarplum_installer_setup::uninstall(front, yes),
        Desktop::Doctor => sugarplum_installer_setup::doctor(front),
    };
    Ok(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Unfinished::Failed) => ExitCode::FAILURE,
        Err(Unfinished::Interrupted) => ExitCode::from(INTERRUPTED),
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn a_development_version_is_not_in_the_help() {
        let words = ["sugarplum", "update", "--from", "/home/me/a build"];
        let Command::Desktop(Desktop::Update { from }) = Cli::parse_from(words).command else {
            panic!("another command");
        };
        assert_eq!(from, Some("/home/me/a build".into()));
        let mut command = Cli::command();
        let update = command.find_subcommand_mut("update").unwrap();
        let help = update.render_long_help().to_string();
        assert!(help.contains("apt") && !help.contains("from"), "{help}");
    }
}
