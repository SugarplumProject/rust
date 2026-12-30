//! Reading the installer with as few rights as possible: the unit that does it, and what runs in there.

use std::error::Error as _;
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;

use sugarplum_installer_apple_media::{
    BIG_SUR, Error, Installer, Options, Phase, Progress, extract,
};
use sugarplum_paths as paths;

use crate::installer::for_each_line;
use crate::machine::Machine;
use crate::progress::{Code, Event, Outcome, Writer};
use crate::service::{Log, failure, is_no_space};
use crate::start::SERVICE;

/// The unit that unpacks.
pub(crate) const UNPACK_SERVICE: &str = "sugarplum-setup-unpack.service";

/// The user in `systemd/sugarplum-setup.sysusers.conf`.
pub(crate) const USER: &str = "sugarplum-setup";

/// What the unit may not do. It needs nothing but the open installer, the staging folder and memory.
const SANDBOX: &[&str] = &[
    "NoNewPrivileges=yes",
    "CapabilityBoundingSet=",
    "ProtectSystem=strict",
    "ProtectHome=yes",
    "PrivateTmp=yes",
    "PrivateDevices=yes",
    "PrivateNetwork=yes",
    "PrivateIPC=yes",
    "ProtectProc=invisible",
    "ProtectClock=yes",
    "ProtectControlGroups=yes",
    "ProtectHostname=yes",
    "ProtectKernelLogs=yes",
    "ProtectKernelModules=yes",
    "ProtectKernelTunables=yes",
    // No sockets at all: see SystemCallFilter. This is only a second line of defence. systemd-run does not know `none`.
    "RestrictAddressFamilies=AF_UNIX",
    "RestrictNamespaces=yes",
    "RestrictRealtime=yes",
    "RestrictSUIDSGID=yes",
    "LockPersonality=yes",
    "MemoryDenyWriteExecute=yes",
    "SystemCallArchitectures=native",
    "SystemCallFilter=@system-service",
    // Taken out of that again: all that a socket needs, and io_uring, which does the same without these calls. Who reads the installer may
    // be taken over by it, and could send one of its open files through a socket to a program outside. That one could still write to it
    // after root has compared the files with Apple's.
    "SystemCallFilter=~@network-io io_uring_setup io_uring_enter io_uring_register",
    "SystemCallErrorNumber=EPERM",
    "UMask=0022",
    "LimitCORE=0",
];

/// Unpacks Apple's files into the new folder [`paths::unpacked_apple`] in a unit of its own. They belong to its user, and may be anything.
pub(crate) fn run_unit(machine: &Machine, installer: File, log: &Log) -> Result<(), Outcome> {
    // Its user has a folder of its own in one that is root's, and that nobody else can enter. If that user could open the outer one, a
    // program outside could open a file in there, which is as bad as getting it through a socket.
    let outer = machine.at(&paths::setup_staging());
    let own = machine.at(&paths::setup_unpack_dir());
    let owner = machine.owner.user.to_string();
    for (folder, mode, owner) in [(&outer, "0710", &*owner), (&own, "0700", USER)] {
        let made = machine
            .command("install")
            .args(["-d", "-m", mode, "-o", owner, "-g", USER])
            .arg(folder)
            .stdin(Stdio::null())
            .status()
            .map_err(failure("could not run install"))?;
        if !made.success() {
            let text = format_args!("could not make {} for {USER}: {made}", folder.display());
            return Err(Outcome::failure(Code::Failed, text));
        }
    }
    let mut writable = std::ffi::OsString::from("--property=ReadWritePaths=");
    writable.push(&own);
    let mut child = machine
        .command("systemd-run")
        .args(["--quiet", "--collect", "--wait", "--pipe"])
        .args(["--service-type=exec", "--unit", UNPACK_SERVICE])
        .arg(format!("--property=User={USER}"))
        // It must not go on without the service.
        .arg(format!("--property=BindsTo={SERVICE}"))
        .arg(format!("--property=After={SERVICE}"))
        .args(SANDBOX.iter().map(|rule| format!("--property={rule}")))
        .arg(writable)
        .arg("--")
        .arg(&machine.program)
        .args(["internal", "unpack"])
        .arg(machine.at(&paths::unpacked_apple()))
        // Open already, since its user could not enter the folder that it is in.
        .stdin(installer)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failure("could not run systemd-run"))?;
    let mut answer = None;
    let read = child.stdout.take().map_or(Ok(()), |stdout| {
        for_each_line(stdout, |line| match Event::from_line(line) {
            Ok(event @ Event::Progress { .. }) => log.write(event),
            Ok(Event::Result(outcome)) => answer = Some(outcome),
            _ => {}
        })
    });
    let status = child
        .wait()
        .map_err(failure("could not wait for systemd-run"))?;
    read.map_err(failure("could not read what the unpacking says"))?;
    match answer {
        Some(outcome) if outcome.code == Code::Ok && status.success() => Ok(()),
        // Only these, because it could say anything.
        Some(outcome) if matches!(outcome.code, Code::Installer | Code::NoSpace) => {
            Err(Outcome::failure(outcome.code, outcome.text))
        }
        _ => {
            let text = format_args!(
                "the unpacking ended without a result ({status}). `journalctl -u {SERVICE}` can have more"
            );
            Err(Outcome::failure(Code::Failed, text))
        }
    }
}

/// Unpacks Apple's files from an open installer to a new folder, and writes progress lines to `output`. This is what runs in the unit.
///
/// # Errors
///
/// Why they could not be unpacked. The last line says the same.
pub fn unpack(
    installer: impl AsFd,
    folder: &Path,
    output: impl io::Write + Send,
) -> Result<(), Outcome> {
    let writer = Mutex::new(Writer::new(output));
    let write = |event| {
        if let Ok(mut writer) = writer.lock() {
            // Without a reader there is nobody to tell.
            let _ = writer.write(event);
        }
    };
    let report = |progress: Progress| {
        if progress.phase == Phase::Unpacking {
            write(Event::Progress {
                done: progress.done,
                total: progress.total,
            });
        }
    };
    let options = Options {
        progress: Some(&report),
        ..Options::default()
    };
    let result = installer
        .as_fd()
        .try_clone_to_owned()
        .map_err(Error::Read)
        .and_then(|file| Installer::from_file(file.into()))
        .and_then(|installer| extract(&installer, &BIG_SUR, folder, &options))
        .map(drop)
        .map_err(|error| {
            let code = match &error {
                Error::Write { source, .. } if is_no_space(source) => Code::NoSpace,
                Error::Write { .. } | Error::OutputExists(_) => Code::Failed,
                _ => Code::Installer,
            };
            Outcome::failure(code, with_sources(&error))
        });
    write(Event::Result(match &result {
        Ok(()) => Outcome::ok(),
        Err(outcome) => outcome.clone(),
    }));
    result
}

/// An error and what caused it.
pub(crate) fn with_sources(error: &Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(error) = source {
        // Writing to a string can't fail.
        let _ = write!(text, ": {error}");
        source = error.source();
    }
    text
}
