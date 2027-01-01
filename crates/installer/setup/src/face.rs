//! What the commands say and ask. How that looks is up to who implements [`Face`].

use zeroize::Zeroizing;

use crate::progress::{Code, Step};

/// How a line is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Begins a part.
    Title,
    /// Just says something.
    Plain,
    /// One of a list.
    Item,
    /// Something is as it should be.
    Good,
    /// Something could be better, but works.
    Warning,
    /// Something could not be checked.
    Unchecked,
}

/// Something that keeps a command from its work, or that `doctor` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// What is wrong.
    pub what: String,
    /// What to do now.
    pub next: String,
    /// What the part that failed said itself, which is for who looks into it.
    pub detail: Option<String>,
}

/// How something that takes a while ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It is done.
    Done,
    /// It failed. The problem comes next.
    Failed,
    /// There is nothing to say about it, because its result comes next or nobody waited for it.
    Left,
}

/// The side of a command that the user sees. All that a command says goes through this.
///
/// The methods that ask return `None` if the user does not want to go on.
pub trait Face: Sync {
    /// Says something.
    fn say(&self, tone: Tone, text: &str);

    /// Says what is wrong.
    fn problem(&self, problem: &Problem);

    /// Whether there is somebody to ask.
    fn can_ask(&self) -> bool;

    /// Asks where the installer is.
    fn ask_installer(&self) -> Option<String>;

    /// Asks for the key, and does not show what is typed.
    fn ask_key(&self) -> Option<Zeroizing<String>>;

    /// Asks a question that has a yes and a no.
    fn confirm(&self, question: &str) -> Option<bool>;

    /// Something begins that takes a while. What began before is done.
    fn begin(&self, what: &str);

    /// How far that is, in bytes.
    fn progress(&self, done: u64, total: u64);

    /// It is over.
    fn end(&self, end: End);
}

/// Why a command did not do what it is for. The [`Face`] has said it already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfinished {
    /// Something is wrong.
    Failed,
    /// The user did not want to go on, or to go on watching.
    Interrupted,
}

impl Problem {
    pub(crate) fn new(what: impl Into<String>, next: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            next: next.into(),
            detail: None,
        }
    }

    pub(crate) fn because(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into()).filter(|detail| !detail.is_empty());
        self
    }

    /// What a result code means for the user. `again` is the command that was run.
    pub(crate) fn of(code: Code, again: &str) -> Self {
        let again = format!("`sugarplum {again}`");
        match code {
            Code::Installer => Self::new(
                "That installer didn't work.",
                "The download may be incomplete. Get the macOS Big Sur 11.7.11 installer again, then run `sugarplum setup` once more.",
            ),
            Code::InstallerUnreadable => Self::new(
                "Your installer is in a place that only you can read, and the setup runs as root.",
                "Copy it to a folder on a disk of this computer, for example /var/tmp, then run `sugarplum setup` again and give it the copy.",
            ),
            Code::Key => Self::new(
                "Your decryption key is missing, or it isn't the right one.",
                "Run `sugarplum setup` and paste it again.",
            ),
            Code::NoSpace => Self::new(
                "The disk is full.",
                format!(
                    "Free up some space, then run {again} again. What was there before still works."
                ),
            ),
            Code::Session => Self::new(
                "Somebody is using Sugarplum right now.",
                format!(
                    "Log out of the Sugarplum desktop, then run {again} again from another one."
                ),
            ),
            Code::Darling => Self::new(
                "A Mac app is still running in the background.",
                format!("Restart the computer, then run {again} again."),
            ),
            Code::Locked => Self::new(
                "Sugarplum is busy: it is being set up or removed, or somebody is logging in to it.",
                format!("Wait until that is done, then run {again} again."),
            ),
            Code::NoPrevious => Self::new(
                "There is no earlier version to go back to.",
                "You don't have to do anything. There will be one after the next update.",
            ),
            Code::PreviousDamaged => Self::new(
                "That version is damaged, so you still have the one you had.",
                "Run `sugarplum doctor` to check this one.",
            ),
            Code::NoVersion => Self::new(
                "There is no installed version with that name or ID.",
                "Run `sugarplum versions` to see which ones there are.",
            ),
            Code::VersionNeeded => Self::new(
                "That version is in use, or it is the one that comes back after the temporary one.",
                "Switch to another one first, with `sugarplum switch`. Nothing was changed.",
            ),
            Code::Stopped => Self::new(
                "It was stopped before it was done.",
                format!("Run {again} again. It cleans up and starts over."),
            ),
            Code::Arguments => Self::new(
                "Sugarplum made a mistake. It's not your fault.",
                "Please report it at https://github.com/SugarplumProject/sugarplum/issues, with the details below.",
            ),
            Code::Ok | Code::Failed => Self::new(
                "Something went wrong.",
                "Run `sugarplum doctor` to see what needs fixing. The details below can help too.",
            ),
        }
    }
}

/// What the user reads while a step runs.
pub(crate) const fn label(step: Step) -> &'static str {
    match step {
        Step::Unpack => "Unpacking macOS's files",
        Step::Compare => "Checking that they are Apple's",
        Step::Check => "Checking that nobody is using Sugarplum",
        Step::Apple => "Putting macOS's files in place",
        Step::Key => "Putting your key in place",
        Step::Payload => "Installing Sugarplum's own files",
        Step::Image => "Putting the system together",
        Step::Verify => "Checking the other version",
        Step::Switch => "Switching over",
        Step::Session => "Adding Sugarplum to the login screen",
        Step::Clean => "Tidying up",
        Step::Remove => "Removing the files",
        Step::Unknown => "Working",
    }
}
