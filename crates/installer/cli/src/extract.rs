//! `sugarplum extract`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use anyhow::Context;
use clap::Args;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use sugarplum_installer_apple_media::{
    BIG_SUR, Installer, Options, Phase, Progress, SoftwareUpdate, extract,
};

/// Unpack Apple's files from a macOS Big Sur installer
#[derive(Args)]
pub(crate) struct Arguments {
    /// InstallAssistant.pkg, SharedSupport.dmg, or a USB stick or image made by createinstallmedia
    installer: PathBuf,
    /// The folder to make for the files
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// Also unpack what only the test harness uses
    #[arg(long)]
    extras: bool,
}

/// How many percent are between two lines.
const STEP: u64 = 5;

pub(crate) fn run(arguments: &Arguments) -> anyhow::Result<()> {
    let start = Instant::now();
    let installer = Installer::open(&arguments.installer)
        .with_context(|| arguments.installer.display().to_string())?;
    eprintln!("The installer has macOS {}.", installer.version());

    // Without this a signal would leave a folder with a few gigabytes.
    let cancel = Arc::new(AtomicBool::new(false));
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        // The second one ends the program at once, in case the first does not.
        signal_hook::flag::register_conditional_shutdown(signal, 1, Arc::clone(&cancel))
            .and_then(|_| signal_hook::flag::register(signal, Arc::clone(&cancel)))
            .context("could not handle signals")?;
    }

    let next = AtomicU64::new(0);
    let report = |progress: Progress| match progress.phase {
        Phase::Unpacking => {
            let percent = (progress.done * 100)
                .checked_div(progress.total)
                .unwrap_or(100);
            let step = percent - percent % STEP;
            if next.fetch_max(step + STEP, Ordering::Relaxed) <= step {
                eprintln!("Unpacking: {step} %");
            }
        }
        Phase::Checking => eprintln!("Checking the files"),
    };
    let options = Options {
        extras: arguments.extras,
        progress: Some(&report),
        cancel: Some(&cancel),
    };
    let extracted = extract(&installer, &BIG_SUR, &arguments.out, &options)?;
    let megabytes = extracted.bytes / 1_000_000;
    eprintln!(
        "{} files ({megabytes} MB) are in {} after {} s.",
        extracted.files,
        arguments.out.display(),
        start.elapsed().as_secs()
    );
    Ok(())
}
