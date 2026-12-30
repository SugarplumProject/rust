//! Going back to the version before, and removing Sugarplum: what `sudo` runs for that.
//!
//! These don't go through the service. They are short, have no secret and read nothing that isn't ours, and `install.sh` puts things back
//! if it is stopped.

use std::ffi::OsStr;
use std::io::Write;
use std::sync::{Mutex, PoisonError};

use crate::installer;
use crate::machine::Machine;
use crate::progress::{Event, Outcome, Step, Writer};
use crate::source::Source;
use crate::start::lock;

/// This many lines of what `install.sh` said are shown if it failed.
const DETAILS: usize = 6;

/// What to do with the installed version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undo {
    /// Go back to the version before.
    Rollback,
    /// Remove Sugarplum.
    Uninstall,
}

impl Undo {
    const fn command(self) -> &'static str {
        match self {
            Self::Rollback => "rollback",
            Self::Uninstall => "uninstall",
        }
    }

    fn steps(self) -> Vec<Step> {
        match self {
            Self::Rollback => vec![Step::Check, Step::Verify, Step::Switch, Step::Session],
            Self::Uninstall => vec![Step::Check, Step::Remove],
        }
    }
}

/// Does it, and writes the same lines to `output` as the service does to its file. No setup can begin meanwhile.
///
/// The caller must not end on a signal: `install.sh` gets that too, and says how it ended.
///
/// # Errors
///
/// Why it is not done. The last line says the same.
pub fn undo(machine: &Machine, undo: Undo, output: impl Write + Send) -> Result<(), Outcome> {
    let writer = Mutex::new(Writer::new(output));
    let write = |event| {
        // Without a reader there is nobody to tell, and it is done all the same.
        let _ = writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write(event);
    };
    let said = Mutex::new(Vec::new());
    write(Event::Start {
        steps: undo.steps(),
    });
    let result = lock(machine)
        .map_err(|error| error.outcome())
        .and_then(|_lock| {
            installer::run(
                machine,
                &Source::Package,
                &[OsStr::new(undo.command())],
                &write,
                &|line| {
                    said.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(line.to_owned());
                },
            )
        });
    write(Event::Result(match &result {
        Ok(()) => Outcome::ok(),
        Err(outcome) => {
            // The reason is one of them, and can be about the others. It need not be the last, as there are two outputs.
            let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
            said.retain(|line| line.strip_prefix("install.sh: ").unwrap_or(line) != outcome.text);
            let details = said[said.len().saturating_sub(DETAILS)..].join("; ");
            let mut outcome = outcome.clone();
            if !details.is_empty() {
                outcome =
                    Outcome::failure(outcome.code, format_args!("{} ({details})", outcome.text));
            }
            outcome
        }
    }));
    result
}
