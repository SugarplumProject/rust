//! How far the setup is, as lines of JSON. `docs/SETUP_PROGRESS.md` describes them for other programs.

use std::fmt;
use std::io::{self, Write};

use serde::{Deserialize, Serialize};

/// The version of the format. It gets larger when a reader of an older one would misunderstand it, not when there is more to read.
pub const VERSION: u32 = 1;

/// A text in a result has no more characters.
const MAX_TEXT: usize = 2000;

/// What a line says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Event {
    /// The first line.
    Start {
        /// The steps to come, in order.
        steps: Vec<Step>,
    },
    /// A step begins, and the one before is done.
    Step {
        /// Which one.
        step: Step,
    },
    /// How far the step is. Not every step says that.
    Progress {
        /// How many bytes are done.
        done: u64,
        /// How many there are.
        total: u64,
    },
    /// The last line.
    Result(Outcome),
    /// Something of a later version, to be ignored.
    #[serde(other)]
    Unknown,
}

/// A part of the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// Unpacks Apple's files from the installer.
    Unpack,
    /// Compares them with the hashes of Apple's release.
    Compare,
    /// Looks whether somebody uses Sugarplum. This and the following are steps of `install.sh`.
    Check,
    /// Installs Apple's files.
    Apple,
    /// Installs the key.
    Key,
    /// Installs our files.
    Payload,
    /// Makes the system image.
    Image,
    /// Checks the version to switch to, which is there already.
    Verify,
    /// Switches to the other version.
    Switch,
    /// Installs the entry in the login screen.
    Session,
    /// Removes what is not used any more.
    Clean,
    /// Removes Sugarplum, or a version of it.
    Remove,
    /// One of a later version.
    #[serde(other)]
    Unknown,
}

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// For programs.
    pub code: Code,
    /// For people: what went wrong, on one line. It is empty if nothing did.
    pub text: String,
}

/// How it ended, for programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Code {
    /// All is done.
    Ok,
    /// The installer can't be read, is damaged or is for another macOS.
    Installer,
    /// The user can read the installer, but root can't.
    InstallerUnreadable,
    /// The key is missing or wrong.
    Key,
    /// The disk is full, or would be.
    NoSpace,
    /// Somebody is logged in to a Sugarplum session.
    Session,
    /// A Darling that uses the installed files runs.
    Darling,
    /// Another installation runs.
    Locked,
    /// There is no version to go back to.
    NoPrevious,
    /// The version to switch to, or to go back to, is damaged.
    PreviousDamaged,
    /// There is no installed version of that name.
    NoVersion,
    /// The version can't be removed, because it is in use or will be after the temporary one.
    VersionNeeded,
    /// It was stopped before it was done.
    Stopped,
    /// `install.sh` did not understand its arguments, which is a bug.
    Arguments,
    /// Anything else, also what a later version has another code for.
    #[serde(other)]
    Failed,
}

/// Why a line can't be read.
#[derive(Debug, thiserror::Error)]
pub enum LineError {
    /// It is of a format that this program does not know.
    #[error(
        "the progress is in version {0} of its format, and this program knows version {VERSION}"
    )]
    Newer(u32),
    /// It is no line of this format.
    #[error("this is no line of a progress file")]
    Invalid(#[from] serde_json::Error),
}

#[derive(Serialize, Deserialize)]
struct Line {
    version: u32,
    #[serde(flatten)]
    event: Event,
}

/// Writes the lines. Each is written at once, so that a reader sees no half of one unless the disk is full.
#[derive(Debug)]
pub struct Writer<W> {
    output: W,
    /// The last percentage of this step.
    percent: Option<u64>,
}

impl Event {
    /// Reads a line, with or without its end.
    ///
    /// # Errors
    ///
    /// If it is of a newer version or no such line.
    pub fn from_line(line: &str) -> Result<Self, LineError> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let Version { version } = serde_json::from_str(line)?;
        if version > VERSION {
            return Err(LineError::Newer(version));
        }
        Ok(serde_json::from_str::<Line>(line)?.event)
    }
}

impl Step {
    /// The step that `install.sh --progress` names.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        serde_json::from_value(name.into()).unwrap_or(Self::Unknown)
    }
}

impl Outcome {
    /// Everything went well.
    #[must_use]
    pub const fn ok() -> Self {
        Self {
            code: Code::Ok,
            text: String::new(),
        }
    }

    /// Something went wrong. The text can have parts of a file or of another program's output, so it is made one line without anything
    /// that a terminal acts on.
    #[must_use]
    pub fn failure(code: Code, text: impl fmt::Display) -> Self {
        let text = text.to_string();
        let mut short: String = text
            .trim()
            .chars()
            .map(|char| if char.is_control() { ' ' } else { char })
            .take(MAX_TEXT)
            .collect();
        if short.len() < text.trim().len() {
            short.push('…');
        }
        Self { code, text: short }
    }
}

impl Code {
    /// What an exit code of `install.sh` means. Its header lists them.
    #[must_use]
    pub const fn from_exit_code(code: Option<i32>) -> Self {
        match code {
            Some(0) => Self::Ok,
            Some(2) => Self::Arguments,
            Some(3) => Self::Session,
            Some(4) => Self::Darling,
            Some(5) => Self::Locked,
            Some(6) => Self::NoPrevious,
            Some(7) => Self::NoSpace,
            Some(8) => Self::Key,
            Some(9) => Self::PreviousDamaged,
            Some(10) => Self::NoVersion,
            Some(11) => Self::VersionNeeded,
            // Without a code it was ended by a signal that it could not handle.
            Some(130 | 143) | None => Self::Stopped,
            Some(_) => Self::Failed,
        }
    }
}

impl<W: Write> Writer<W> {
    /// Writes to `output`, which should have no buffer.
    pub const fn new(output: W) -> Self {
        Self {
            output,
            percent: None,
        }
    }

    /// Writes a line. Progress within the same percent as before is left out.
    ///
    /// # Errors
    ///
    /// If it can't be written.
    pub fn write(&mut self, event: Event) -> io::Result<()> {
        match event {
            Event::Step { .. } => self.percent = None,
            Event::Progress { done, total } => {
                let percent = u128::from(done) * 100 / u128::from(total.max(1));
                let percent = Some(percent.min(100) as u64);
                if percent <= self.percent {
                    return Ok(());
                }
                self.percent = percent;
            }
            Event::Start { .. } | Event::Result(_) | Event::Unknown => {}
        }
        let mut line = serde_json::to_vec(&Line {
            version: VERSION,
            event,
        })?;
        line.push(b'\n');
        self.output.write_all(&line)?;
        self.output.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(events: impl IntoIterator<Item = Event>) -> String {
        let mut writer = Writer::new(Vec::new());
        for event in events {
            writer.write(event).unwrap();
        }
        String::from_utf8(writer.output).unwrap()
    }

    #[test]
    fn lines_are_as_documented() {
        let documentation = include_str!("../../../../docs/SETUP_PROGRESS.md");
        let (_, example) = documentation.split_once("```json\n").unwrap();
        let (example, _) = example.split_once("```").unwrap();
        let events = example.lines().map(|line| Event::from_line(line).unwrap());
        assert_eq!(written(events), example);
    }

    #[test]
    fn all_names_are_documented() {
        let documentation = include_str!("../../../../docs/SETUP_PROGRESS.md");
        let steps = [
            Step::Unpack,
            Step::Compare,
            Step::Check,
            Step::Apple,
            Step::Key,
            Step::Payload,
            Step::Image,
            Step::Verify,
            Step::Switch,
            Step::Session,
            Step::Clean,
            Step::Remove,
        ];
        let codes = [
            Code::Ok,
            Code::Installer,
            Code::InstallerUnreadable,
            Code::Key,
            Code::NoSpace,
            Code::Session,
            Code::Darling,
            Code::Locked,
            Code::NoPrevious,
            Code::PreviousDamaged,
            Code::NoVersion,
            Code::VersionNeeded,
            Code::Stopped,
            Code::Arguments,
            Code::Failed,
        ];
        let names = steps
            .map(|step| serde_json::to_value(step).unwrap())
            .into_iter()
            .chain(codes.map(|code| serde_json::to_value(code).unwrap()));
        for name in names {
            let cell = format!("| `{}` |", name.as_str().unwrap());
            assert!(documentation.contains(&cell), "{cell}");
        }
    }

    #[test]
    fn what_a_later_version_adds_is_no_error() {
        let read = |line: &str| Event::from_line(line).unwrap();
        assert_eq!(
            read(r#"{"version":1,"type":"advice","text":"?"}"#),
            Event::Unknown
        );
        assert_eq!(
            read(r#"{"version":1,"type":"step","step":"dance","tempo":3}"#),
            Event::Step {
                step: Step::Unknown
            }
        );
        let Event::Result(outcome) =
            read(r#"{"version":1,"type":"result","code":"eclipse","text":"dark"}"#)
        else {
            panic!();
        };
        assert_eq!(outcome, Outcome::failure(Code::Failed, "dark"));
    }

    #[test]
    fn what_can_not_be_understood_is_an_error() {
        let newer = Event::from_line(r#"{"version":2,"type":"result","verdict":"ok"}"#);
        assert!(matches!(newer, Err(LineError::Newer(2))), "{newer:?}");
        for line in ["", "step apple", "{}", r#"{"type":"step","step":"apple"}"#] {
            let result = Event::from_line(line);
            assert!(matches!(result, Err(LineError::Invalid(_))), "{result:?}");
        }
    }

    #[test]
    fn progress_is_written_once_a_percent() {
        let progress = |done| Event::Progress { done, total: 1000 };
        let step = Event::Step {
            step: Step::Compare,
        };
        let text = written((0..=1000).map(progress).chain([
            progress(3),
            progress(9999),
            step,
            progress(0),
        ]));
        assert_eq!(text.lines().count(), 101 + 2);
        // Nothing to do is no reason to divide by zero.
        assert_ne!(written([Event::Progress { done: 0, total: 0 }]), "");
    }

    #[test]
    fn a_text_is_one_short_line() {
        let outcome = Outcome::failure(Code::Failed, "\u{1b}[2Jaway\nand\rover\n");
        assert_eq!(outcome.text, " [2Jaway and over");
        let long = Outcome::failure(Code::Failed, "ß".repeat(MAX_TEXT + 1)).text;
        assert_eq!(long.chars().count(), MAX_TEXT + 1);
        assert!(long.ends_with("ß…"));
    }
}
