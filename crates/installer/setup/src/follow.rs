//! What the user's side has to do with root's: starting it with `sudo`, and reading how far it is.

use std::fs::File;
use std::io::{self, Read, Write};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use sugarplum_paths as paths;

use crate::installer::for_each_line;
use crate::machine::Machine;
use crate::progress::{Code, Event, LineError, Outcome};
use crate::start::is_running;

/// How often the progress file is looked at.
const INTERVAL: Duration = Duration::from_millis(100);

/// After so many looks without a new line it is checked whether the service runs at all.
const PATIENCE: u32 = 20;

/// Runs a hidden subcommand as root, with its arguments, and with `sudo` if this is not root. `input` goes to its standard input, and `show` gets its progress.
///
/// It returns `None` if the subcommand did not run, for example because the password was wrong. `sudo` says why.
pub(crate) fn as_root(
    machine: &Machine,
    subcommand: &[&str],
    input: Option<&[u8]>,
    show: &mut dyn FnMut(&Event),
) -> io::Result<Option<Outcome>> {
    let mut command = if machine.is_root {
        machine.command(&machine.program)
    } else {
        let mut command = machine.command("sudo");
        command.arg("--").arg(&machine.program);
        command
    };
    let mut child = command
        .arg("internal")
        .args(subcommand)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .spawn()?;
    // sudo asks for the password on the terminal, not here.
    if let (Some(input), Some(mut pipe)) = (input, child.stdin.take()) {
        // If nobody reads it, there is no result either.
        let _ = pipe.write_all(input);
    }
    let mut outcome = None;
    if let Some(output) = child.stdout.take() {
        for_each_line(output, |line| match Event::from_line(line) {
            Ok(Event::Result(result)) => outcome = Some(result),
            Ok(event) => show(&event),
            Err(_) => {}
        })?;
    }
    child.wait()?;
    Ok(outcome)
}

/// Shows the progress of the service until it ends. It returns `None` if it was interrupted, and the service goes on then.
pub(crate) fn follow(
    machine: &Machine,
    interrupted: &AtomicBool,
    show: &mut dyn FnMut(&Event),
) -> io::Result<Option<Outcome>> {
    let mut file = File::open(machine.at(&paths::setup_progress()))?;
    let mut unread = Vec::new();
    let mut idle = 0;
    loop {
        if interrupted.load(Ordering::Relaxed) {
            return Ok(None);
        }
        // Asked before the file is read, so that a last line is not missed.
        let mut is_over = false;
        if idle >= PATIENCE {
            idle = 0;
            is_over = matches!(is_running(machine), Ok(false));
        }
        if file.read_to_end(&mut unread)? > 0 {
            idle = 0;
        } else {
            idle += 1;
        }
        while let Some(end) = unread.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = unread.drain(..=end).collect();
            match Event::from_line(&String::from_utf8_lossy(&line)) {
                Ok(Event::Result(outcome)) => return Ok(Some(outcome)),
                Ok(event) => show(&event),
                Err(error @ LineError::Newer(_)) => return Err(io::Error::other(error)),
                Err(LineError::Invalid(_)) => {}
            }
        }
        if is_over {
            let text = "the setup ended without a result";
            return Ok(Some(Outcome::failure(Code::Stopped, text)));
        }
        thread::sleep(INTERVAL);
    }
}
