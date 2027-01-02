//! The parts of the commands that other programs start: `sudo` and systemd.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, bail};
use clap::Subcommand;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use sugarplum_installer_setup::progress::{Event, Outcome, Writer};
use sugarplum_installer_setup::{
    Change, Machine, VersionKey, change, clean_up, run, start, unpack,
};

/// Not for people.
#[derive(Subcommand)]
pub(crate) enum Command {
    /// Starts the setup service with the request and the key on stdin, as root
    Start,
    /// Is the setup service
    Run,
    /// Puts everything in order after the setup service
    CleanUp,
    /// Unpacks the installer that is open as stdin, in a sandbox
    Unpack {
        /// The folder to make for the files
        folder: PathBuf,
    },
    /// Goes back to the version before, as root
    Rollback,
    /// Switches to an installed version, as root
    Switch {
        /// Its name or its ID
        version: VersionKey,
    },
    /// Removes the installed versions of a name, as root
    Remove {
        /// Their name, or the ID of one
        version: VersionKey,
    },
    /// Removes Sugarplum, as root
    Uninstall,
}

/// All but `run` and `clean-up` print progress lines, of which the last has the outcome.
pub(crate) fn run_command(command: Command) -> anyhow::Result<ExitCode> {
    let is_root = rustix::process::geteuid().is_root();
    if let Command::Unpack { folder } = &command {
        if is_root {
            bail!("the installer is not to be read as root");
        }
        return Ok(code(&unpack(io::stdin(), folder, io::stdout())));
    }
    if !is_root {
        bail!("this is a part of other `sugarplum` commands, which start it as root");
    }
    let machine = Machine::this(None).context("could not find this program")?;
    Ok(match command {
        Command::Start => {
            let stop = Arc::new(AtomicBool::new(false));
            handle_signals(&stop)?;
            let result = start(&machine, io::stdin().lock(), &stop);
            let result = result.map_err(|error| error.outcome());
            let outcome = result.clone().err().unwrap_or_else(Outcome::ok);
            Writer::new(io::stdout())
                .write(Event::Result(outcome))
                .context("could not say how it went")?;
            code(&result)
        }
        Command::Run => {
            let result = run(&machine);
            if let Err(outcome) = &result {
                eprintln!("sugarplum: {}", outcome.text);
            }
            code(&result)
        }
        Command::Rollback => change_to(&machine, &Change::Rollback)?,
        Command::Switch { version } => change_to(&machine, &Change::Switch(version))?,
        Command::Remove { version } => change_to(&machine, &Change::Remove(version))?,
        Command::Uninstall => change_to(&machine, &Change::Uninstall)?,
        Command::CleanUp | Command::Unpack { .. } => {
            clean_up(&machine);
            ExitCode::SUCCESS
        }
    })
}

fn change_to(machine: &Machine, what: &Change) -> anyhow::Result<ExitCode> {
    // install.sh gets the signal too, and puts things back. This has to wait for that and say how it ended.
    handle_signals(&Arc::default())?;
    Ok(code(&change(machine, what, io::stdout())))
}

/// The signals that ask this program to end set `flag` instead.
fn handle_signals(flag: &Arc<AtomicBool>) -> anyhow::Result<()> {
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        signal_hook::flag::register(signal, Arc::clone(flag))
            .context("could not handle signals")?;
    }
    Ok(())
}

const fn code(result: &Result<(), Outcome>) -> ExitCode {
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
