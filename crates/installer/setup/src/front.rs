//! `sugarplum setup` and `sugarplum update`, as far as they need no root.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use sugarplum_env::setup as vars;
use sugarplum_installer_apple_media::Error;
use sugarplum_paths as paths;
use zeroize::Zeroizing;

use crate::computer::{self, LoginScreen, gigabytes};
use crate::face::{End, Face, Problem, Tone, Unfinished, label};
use crate::follow::{as_root, follow};
use crate::inspect::{self, Finding};
use crate::machine::Machine;
use crate::progress::{Code, Event, Outcome};
use crate::source::Source;
use crate::start::{MAX_INPUT, Request, is_running};

/// A file with a key is not longer, whatever is around the key.
const MAX_KEY_FILE: u64 = 4096;

/// The hidden subcommand that starts the service.
const START: &str = "start";

const KEY_TITLE: &str = "One more thing: your decryption key";
const KEY_TEXT: &str = "Some of macOS's own apps, like Finder, are encrypted. Sugarplum needs a 64-character key to open them. We can't include it, so please paste yours here. It stays on this computer, and you only need to enter it once.";
const WRONG_KEY: &str = "That key didn't work. It should be exactly 64 characters, so check that nothing was cut off when you copied it.";

/// What a command works with.
#[derive(Clone, Copy)]
pub struct Front<'a> {
    /// The computer.
    pub machine: &'a Machine,
    /// Who reads what it says.
    pub face: &'a dyn Face,
    /// Becomes `true` when the user presses Ctrl-C.
    pub interrupted: &'a AtomicBool,
}

/// What the user gave [`setup()`] on the command line.
#[derive(Clone, Debug, Default)]
pub struct SetupOptions {
    /// The installer.
    pub installer: Option<PathBuf>,
    /// A file with the key. `-` is the standard input.
    pub key_file: Option<PathBuf>,
}

/// Which command it is. They have the same work, but only `setup` asks for something.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Setup,
    Update,
}

impl Mode {
    const fn name(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Update => "update",
        }
    }
}

/// What is installed.
struct Installed {
    apple: Finding,
    key: Finding,
    /// Whether the system image has to be made again although our files are right.
    makes_image: bool,
    /// Whether nothing is wrong with the image but its contents.
    is_damaged: bool,
    /// Everything else, by what it is.
    others: [(&'static str, Finding); 3],
}

/// Installs Sugarplum, or repairs what is not as it should be.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn setup(front: Front<'_>, options: SetupOptions) -> Result<(), Unfinished> {
    front.face.say(Tone::Title, "Setting up Sugarplum");
    front.install(Mode::Setup, options)
}

/// Installs the files of a new package. It never asks for the installer or the key.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn update(front: Front<'_>) -> Result<(), Unfinished> {
    front.face.say(Tone::Title, "Updating Sugarplum");
    front.install(Mode::Update, SetupOptions::default())
}

impl Front<'_> {
    pub(crate) fn fail<T>(&self, problem: &Problem) -> Result<T, Unfinished> {
        self.face.problem(problem);
        Err(Unfinished::Failed)
    }

    pub(crate) fn is_interrupted(&self) -> bool {
        self.interrupted.load(Ordering::Relaxed)
    }

    /// Says that nothing happened, for a user who does not want to go on.
    pub(crate) fn nothing_changed<T>(&self) -> Result<T, Unfinished> {
        self.face.say(Tone::Plain, "Nothing was changed.");
        Err(Unfinished::Interrupted)
    }

    fn install(&self, mode: Mode, options: SetupOptions) -> Result<(), Unfinished> {
        let system = match computer::check(self.machine) {
            Ok(system) => system,
            Err(problem) => return self.fail(&problem),
        };
        if self.is_setup_running()? {
            self.face.say(
                Tone::Plain,
                "A setup is running already. This is how far it is:",
            );
            return self.watch(mode);
        }
        self.check_package()?;
        self.face.say(
            Tone::Good,
            &format!("Sugarplum can run on this computer ({system})."),
        );
        if let Some(warning) = computer::login_screen(self.machine).warning() {
            self.face.say(Tone::Warning, &warning);
        }

        let Installed {
            apple,
            key,
            makes_image,
            is_damaged,
            others,
        } = self.look(mode)?;
        if apple.is_right() && key.is_right() && others.iter().all(|(_, other)| other.is_right()) {
            self.face.say(
                Tone::Good,
                "Everything is up to date. There is nothing to do.",
            );
            if inspect::needs_restart(self.machine) {
                self.say_what_is_next();
            }
            return Ok(());
        }
        for (what, other) in &others {
            if let Finding::Unknown(why) = other {
                self.face.say(
                    Tone::Unchecked,
                    &format!(
                        "{what} can't be checked, so this installs them again if needed ({why})."
                    ),
                );
            }
        }
        if mode == Mode::Update && !(apple.is_right() && key.is_right()) {
            let what = if !inspect::is_installed(self.machine) {
                "Sugarplum isn't set up on this computer yet."
            } else if apple.is_right() {
                "Your decryption key is missing or damaged."
            } else {
                "Some of macOS's files are missing or damaged."
            };
            let next = "Run `sugarplum setup`. It asks for what it needs.";
            let problem = Problem::new(what, next).because(if apple.is_right() {
                key.why()
            } else {
                apple.why()
            });
            return self.fail(&problem);
        }
        self.refuse_own_session(mode)?;
        let space = self.check_space(!apple.is_right(), makes_image, mode)?;
        self.check_sudo(mode.name())?;

        let installer = match (apple.is_right(), options.installer) {
            (true, None) => None,
            (true, Some(_)) => {
                self.face.say(
                    Tone::Good,
                    "macOS's files are here already, so the installer isn't needed.",
                );
                None
            }
            (false, given) => Some(self.installer(given)?),
        };
        let key = if key.is_right() {
            None
        } else {
            Some(self.key(options.key_file.as_deref())?)
        };
        if self.is_interrupted() {
            return self.nothing_changed();
        }

        self.say_the_plan(installer.is_some(), key.is_some(), is_damaged, &space);
        // With its full size from the start, as growing would leave parts of the key in memory.
        let mut input = Zeroizing::new(Vec::with_capacity(MAX_INPUT));
        let key = key.as_ref().map(|key| key.as_bytes());
        let mut request = Request::new(installer);
        // An update has not looked for that.
        if mode == Mode::Setup {
            request = request.with_repair();
        }
        if let Err(error) = request.send(key, &mut *input) {
            let next = "Move the installer to a folder whose name has only usual characters.";
            let problem = Problem::new("The path of the installer can't be used.", next);
            return self.fail(&problem.because(error.to_string()));
        }
        let started = self.call_root(START, Some(&input), mode.name())?;
        drop(input);
        match started.code {
            Code::Ok => {}
            // Somebody else was faster.
            Code::Locked if self.is_setup_running()? => {}
            Code::Stopped if self.is_interrupted() => return self.nothing_changed(),
            _ => return self.fail(&problem_of(&started, mode.name())),
        }
        self.watch(mode)
    }

    pub(crate) fn is_setup_running(&self) -> Result<bool, Unfinished> {
        is_running(self.machine).or_else(|error| {
            let next = "Restart the computer and try again.";
            self.fail(&Problem::new("systemd doesn't answer.", next).because(error.to_string()))
        })
    }

    /// Whether the package is complete enough to say anything.
    pub(crate) fn check_package(&self) -> Result<(), Unfinished> {
        let package = paths::package_payload();
        let files = [
            paths::install_script(&package),
            paths::image_builder(&package),
            paths::payload_windowserver(&package),
            paths::darling_archive(&package),
        ]
        .map(|file| self.machine.at(&file));
        match files.iter().find(|file| !file.is_file()) {
            None => Ok(()),
            Some(missing) => self.fail(
                &Problem::new(
                    "Parts of the Sugarplum package are missing.",
                    "Install the package again with apt, then try once more.",
                )
                .because(format!("{} is missing", missing.display())),
            ),
        }
    }

    fn look(&self, mode: Mode) -> Result<Installed, Unfinished> {
        self.face.begin("Checking what is here already");
        let apple = inspect::apple(self.machine, self.face, self.interrupted);
        let Ok(apple) = apple else {
            self.face.end(End::Left);
            return self.nothing_changed();
        };
        let key = inspect::key(self.machine);
        let files = inspect::files(self.machine);
        // Without these it is clear that they have to be installed.
        let image = if apple.is_right() && files.is_right() {
            match inspect::is_complete(self.machine) {
                Finding::Right => inspect::image(self.machine),
                finding => finding,
            }
        } else {
            Finding::Missing
        };
        let login = inspect::login(self.machine);
        self.face.end(End::Done);
        let (image, is_damaged) = if image.is_right() && mode == Mode::Setup {
            self.face.begin("Checking the system files");
            let contents =
                inspect::image_contents(self.machine, &paths::current_image(), self.face);
            self.face.end(End::Left);
            let is_damaged = matches!(contents, Finding::Wrong(_));
            if is_damaged && !self.is_interrupted() {
                self.face.say(
                    Tone::Warning,
                    &format!(
                        "Some of the system files were changed or damaged, so this repairs them ({}).",
                        contents.why()
                    ),
                );
            }
            (contents, is_damaged)
        } else {
            (image, false)
        };
        if self.is_interrupted() {
            return self.nothing_changed();
        }
        Ok(Installed {
            apple,
            key,
            makes_image: files.is_right() && !image.is_right(),
            is_damaged,
            others: [
                ("Sugarplum's own files", files),
                ("The system files", image),
                ("The login screen's files", login),
            ],
        })
    }

    /// Without root only the user's own session can be seen. For others `install.sh` refuses later.
    fn refuse_own_session(&self, mode: Mode) -> Result<(), Unfinished> {
        let script = self
            .machine
            .at(&paths::install_script(&paths::package_payload()));
        let status = self
            .machine
            .command("bash")
            .arg(script)
            .args(["in-use", "--root"])
            .arg(&self.machine.root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match status.map(|status| Code::from_exit_code(status.code())) {
            Ok(Code::Session) => self.fail(&Problem::of(Code::Session, mode.name())),
            _ => Ok(()),
        }
    }

    /// What it takes, for people.
    fn check_space(
        &self,
        has_installer: bool,
        makes_image: bool,
        mode: Mode,
    ) -> Result<String, Unfinished> {
        let needed =
            computer::needed_space(self.machine, &Source::Package, has_installer, makes_image);
        let (needed, free) = match (needed, computer::free_space(self.machine)) {
            (Ok(needed), Ok(free)) => (needed, free),
            (Err(error), _) | (_, Err(error)) => {
                let next = "Run `sugarplum doctor` to see more.";
                let problem = Problem::new("The free space can't be checked.", next);
                return self.fail(&problem.because(error.to_string()));
            }
        };
        if free < needed && computer::has_leftovers(self.machine) {
            // The part for root removes them and then looks again.
            self.face.say(
                Tone::Warning,
                &format!(
                    "There may not be enough space: Sugarplum needs {} in /opt, and {} are free. But a setup that was cut short has left files there. This removes them first, and stops if it is still too little.",
                    gigabytes(needed),
                    gigabytes(free)
                ),
            );
            return Ok(gigabytes(needed));
        }
        if free < needed {
            return self.fail(&Problem::new(
                format!(
                    "There isn't enough space: Sugarplum needs {} in /opt, and {} are free.",
                    gigabytes(needed),
                    gigabytes(free)
                ),
                format!(
                    "Free up {} or more, then run `sugarplum {}` again. Nothing was changed.",
                    gigabytes(needed - free),
                    mode.name()
                ),
            ));
        }
        let needed = gigabytes(needed);
        let text = format!(
            "There is enough space: it needs {needed}, and {} are free.",
            gigabytes(free)
        );
        self.face.say(Tone::Good, &text);
        Ok(needed)
    }

    /// Asks for the installer, unless there is a good one already. The path is absolute.
    fn installer(&self, mut given: Option<PathBuf>) -> Result<PathBuf, Unfinished> {
        if given.is_none() && self.face.can_ask() {
            self.face.say(Tone::Title, "First, the macOS installer");
            self.face.say(
                Tone::Plain,
                "Sugarplum runs Apple's own apps, so it needs some files from the macOS Big Sur 11.7.11 installer. That can be InstallAssistant.pkg, or a USB stick or a disk image made with it.",
            );
        }
        loop {
            let path = match given.take() {
                Some(path) => path,
                None if !self.face.can_ask() => {
                    return self.fail(&Problem::new(
                        "Sugarplum needs the macOS Big Sur 11.7.11 installer, and there is nobody to ask for it here.",
                        "Say where it is: `sugarplum setup PATH`.",
                    ));
                }
                None => match self.face.ask_installer() {
                    Some(answer) if answer.trim().is_empty() => continue,
                    Some(answer) => self.path_of(&answer),
                    None => return self.nothing_changed(),
                },
            };
            let path = image_in(&path).unwrap_or(path);
            let problem = match (std::path::absolute(&path), (self.machine.version_of)(&path)) {
                (Ok(absolute), Ok(version)) if version == self.machine.release.version => {
                    let text = format!("That's macOS {version}, the right one.");
                    self.face.say(Tone::Good, &text);
                    return Ok(absolute);
                }
                (_, Ok(version)) => Problem::new(
                    format!("That installer has macOS {version}."),
                    format!(
                        "Sugarplum needs macOS Big Sur {}. Other versions don't work.",
                        self.machine.release.version
                    ),
                ),
                (_, Err(_)) if !path.exists() => Problem::new(
                    format!("There is no file at {}.", path.display()),
                    "Check the path, and that the drive with it is connected.",
                ),
                (_, Err(_)) if path.is_dir() => Problem::new(
                    format!("There is no macOS installer in {}.", path.display()),
                    "Give the installer itself, or the folder of a USB stick that was made with it.",
                ),
                (_, Err(Error::Read(error)))
                    if error.kind() == io::ErrorKind::PermissionDenied =>
                {
                    let is_drive = fs::metadata(&path)
                        .is_ok_and(|metadata| metadata.file_type().is_block_device());
                    Problem::new(
                        format!("You aren't allowed to read {}.", path.display()),
                        if is_drive {
                            "If it's a USB stick, open it first, for example in the file manager. Then give the folder where it shows up, which is usually in /media."
                        } else {
                            "Copy it to your home folder, or change who can read it."
                        },
                    )
                }
                (_, Err(error)) => Problem::new(
                    format!("{} can't be used as an installer.", path.display()),
                    "Check the path. If it's right, the download may be incomplete, so get it again.",
                )
                .because(crate::unpack::with_sources(&error)),
            };
            if !self.face.can_ask() {
                return self.fail(&problem);
            }
            self.face.problem(&problem);
        }
    }

    /// The path that somebody typed, or dropped on the terminal.
    fn path_of(&self, answer: &str) -> PathBuf {
        let answer = answer.trim();
        let plain = ['\'', '"']
            .iter()
            .find_map(|&quote| answer.strip_prefix(quote)?.strip_suffix(quote))
            .unwrap_or(answer);
        if let (Some(rest), Some(user)) = (plain.strip_prefix("~/"), &self.machine.user) {
            return user.home.join(rest);
        }
        let path = PathBuf::from(plain);
        if plain.contains('\\') && !path.exists() {
            return plain.replace('\\', "").into();
        }
        path
    }

    /// The right key, from where the user has it.
    fn key(&self, file: Option<&Path>) -> Result<Zeroizing<String>, Unfinished> {
        fn read(file: &Path) -> io::Result<Zeroizing<String>> {
            let mut text = Zeroizing::new(String::with_capacity(MAX_KEY_FILE as usize));
            if file == Path::new("-") {
                io::stdin().take(MAX_KEY_FILE).read_to_string(&mut text)?;
            } else {
                File::open(file)?
                    .take(MAX_KEY_FILE)
                    .read_to_string(&mut text)?;
            }
            Ok(text)
        }

        let given = match file.map(|file| (file, read(file))) {
            Some((file, Err(error))) => {
                let next = "Check the path after `--dsmos-key-file`.";
                let problem = Problem::new("The file with the key can't be read.", next);
                return self.fail(&problem.because(format!("{}: {error}", file.display())));
            }
            Some((_, Ok(key))) => Some(key),
            None => vars::dsmos_key().map(Zeroizing::new),
        };
        let mut wrong = false;
        if let Some(key) = given {
            if let Some(key) = self.right_key(&key) {
                self.face.say(Tone::Good, "Your key works.");
                return Ok(key);
            }
            wrong = true;
            self.face.problem(&Problem::new(WRONG_KEY, ""));
        }
        if !self.face.can_ask() {
            if wrong {
                return Err(Unfinished::Failed);
            }
            return self.fail(&Problem::new(
                "Sugarplum needs your decryption key, and there is nobody to ask for it here.",
                format!(
                    "Put it in a file and add `--dsmos-key-file FILE`, or set {}.",
                    vars::DSMOS_KEY
                ),
            ));
        }
        self.face.say(Tone::Title, KEY_TITLE);
        self.face.say(Tone::Plain, KEY_TEXT);
        loop {
            let Some(answer) = self.face.ask_key() else {
                return self.nothing_changed();
            };
            if let Some(key) = self.right_key(&answer) {
                self.face.say(Tone::Good, "Your key works.");
                return Ok(key);
            }
            self.face.problem(&Problem::new(WRONG_KEY, ""));
        }
    }

    /// The key without what is around it, if it is the key.
    fn right_key(&self, text: &str) -> Option<Zeroizing<String>> {
        let key = text.trim();
        (self.machine.check_key)(key.as_bytes())
            .ok()
            .map(|()| Zeroizing::new(key.to_owned()))
    }

    fn say_the_plan(&self, has_installer: bool, has_key: bool, is_damaged: bool, space: &str) {
        let say = |tone, text: &str| self.face.say(tone, text);
        say(Tone::Title, "Here is what happens now");
        if has_installer {
            say(
                Tone::Item,
                "Unpack macOS's files from your installer, and check that they are Apple's",
            );
        }
        if has_key {
            say(Tone::Item, "Store your key on this computer");
        }
        if is_damaged {
            say(Tone::Item, "Repair the system files in /opt/sugarplum");
        } else {
            say(Tone::Item, "Install Sugarplum in /opt/sugarplum");
        }
        say(Tone::Item, "Add Sugarplum to the login screen");
        let time = if has_installer {
            format!("This takes a few minutes and up to {space}.")
        } else {
            "This takes a minute or two.".to_owned()
        };
        let password = if self.machine.is_root {
            ""
        } else {
            " You may have to enter your password first."
        };
        say(Tone::Plain, &format!("{time}{password}"));
    }

    /// Fails before anything is asked if there will be no way to become root.
    pub(crate) fn check_sudo(&self, command: &str) -> Result<(), Unfinished> {
        if self.machine.is_root || self.machine.has_program("sudo") {
            return Ok(());
        }
        self.fail(&Problem::new(
            "This changes the system, so it has to run as root, and `sudo` isn't installed.",
            format!("Run it as root instead: `su -c 'sugarplum {command}'`."),
        ))
    }

    /// Runs a part as root, and shows its steps.
    pub(crate) fn call_root(
        &self,
        subcommand: &str,
        input: Option<&[u8]>,
        command: &str,
    ) -> Result<Outcome, Unfinished> {
        match as_root(self.machine, subcommand, input, &mut |event| self.show(event)) {
            Ok(Some(outcome)) => Ok(outcome),
            // It was ended before it could say so, but the service has begun.
            Ok(None) if subcommand == START && self.is_setup_running()? => Ok(Outcome::ok()),
            Ok(None) if self.is_interrupted() => self.nothing_changed(),
            Ok(None) => self.fail(&Problem::new(
                "Nothing was changed, because this didn't get to run as root.",
                format!("Check your password, and that your account may use `sudo`. Then run `sugarplum {command}` again."),
            )),
            Err(error) => self.fail(&Problem::of(Code::Failed, command).because(error.to_string())),
        }
    }

    fn show(&self, event: &Event) {
        match event {
            Event::Step { step } => self.face.begin(label(*step)),
            Event::Progress { done, total } => self.face.progress(*done, *total),
            Event::Start { .. } | Event::Result(_) | Event::Unknown => {}
        }
    }

    /// Shows how far the service is, until it ends or the user presses Ctrl-C.
    fn watch(&self, mode: Mode) -> Result<(), Unfinished> {
        let outcome = follow(self.machine, self.interrupted, &mut |event| {
            self.show(event)
        });
        match outcome {
            Ok(None) => {
                self.face.end(End::Left);
                self.face.say(
                    Tone::Plain,
                    "The setup goes on in the background. Run `sugarplum setup` to see how far it is.",
                );
                Err(Unfinished::Interrupted)
            }
            Ok(Some(outcome)) if outcome.code == Code::Ok => {
                self.face.end(End::Done);
                self.face.say(
                    Tone::Title,
                    match mode {
                        Mode::Setup => "Sugarplum is ready",
                        Mode::Update => "Sugarplum is up to date",
                    },
                );
                self.say_what_is_next();
                Ok(())
            }
            Ok(Some(outcome)) => {
                self.face.end(End::Failed);
                self.fail(&problem_of(&outcome, mode.name()))
            }
            Err(error) => {
                self.face.end(End::Failed);
                let next = "It may still be running. Run `sugarplum setup` in a minute to see how it went.";
                let problem = Problem::new("The progress of the setup can't be read.", next);
                self.fail(&problem.because(error.to_string()))
            }
        }
    }

    fn say_what_is_next(&self) {
        let first = if computer::login_screen(self.machine) == LoginScreen::Missing {
            "Install a login screen and restart your computer"
        } else if !computer::is_login_screen_running(self.machine)
            || inspect::needs_restart(self.machine)
        {
            "Restart your computer"
        } else {
            "Log out"
        };
        let text = format!("{first}, then choose Sugarplum on the login screen.");
        self.face.say(Tone::Plain, &text);
    }
}

/// The disk image with macOS in a folder: that of the app "Install macOS Big Sur", or of a USB stick that has it.
fn image_in(folder: &Path) -> Option<PathBuf> {
    const IMAGE: &str = "Contents/SharedSupport/SharedSupport.dmg";
    let image = folder.join(IMAGE);
    if image.is_file() {
        return Some(image);
    }
    let mut images: Vec<_> = fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "app"))
        .map(|app| app.join(IMAGE))
        .filter(|image| image.is_file())
        .collect();
    images.sort();
    images.into_iter().next()
}

/// The problem that an outcome stands for.
pub(crate) fn problem_of(outcome: &Outcome, command: &str) -> Problem {
    Problem::of(outcome.code, command).because(outcome.text.as_str())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::thread;
    use std::time::Duration;

    use sugarplum_env::with_vars;

    use super::*;
    use crate::testing::{
        Person, RUN_SERVICE, Sandbox, UNPACK, installed_machine, key, new_machine, no_sudo, set_up,
    };
    use crate::{doctor, rollback, uninstall};

    #[test]
    fn a_first_setup_asks_for_what_it_needs() {
        let sandbox = new_machine("first");
        let person = Person::new(&["'~/Big Sur.iso' ", &format!(" {}\n", key())]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("That's macOS 11.0 (1A1), the right one.");
        person.heard("Title: One more thing: your decryption key\nPlain: Some of macOS's own apps, like Finder, are encrypted. Sugarplum needs a 64-character key to open them. We can't include it, so please paste yours here. It stays on this computer, and you only need to enter it once.\nasked: key");
        person.heard("Begin: Unpacking macOS's files");
        person.heard("Title: Sugarplum is ready\nPlain: Log out, then choose Sugarplum");
        let calls = sandbox.calls();
        let sudo: Vec<_> = calls
            .iter()
            .filter(|call| call.starts_with("sudo"))
            .collect();
        assert_eq!(sudo, ["sudo -- /bin/sugarplum internal start"]);
        assert_eq!(sandbox.read(&paths::installed_key()), key());
        person.did_not_hear(key());
        sandbox.assert_no_key(&[&paths::installed_key()]);
    }

    #[test]
    fn nothing_is_asked_if_all_is_given() {
        let sandbox = new_machine("given");
        sandbox.write("root/home/key", &format!("{}\n", key()));
        let person = Person::default();
        let options = SetupOptions {
            installer: Some(sandbox.machine.root.join("home/Big Sur.iso")),
            key_file: Some(sandbox.machine.root.join("home/key")),
        };
        // The option comes first.
        with_vars(&[(vars::DSMOS_KEY, "another")], || {
            setup(person.front(&sandbox), options)
        })
        .unwrap();
        person.heard("Sugarplum is ready");
        fs::remove_file(sandbox.machine.root.join("home/key")).unwrap();
        sandbox.assert_no_key(&[&paths::installed_key()]);
    }

    #[test]
    fn the_key_can_come_from_a_variable() {
        let sandbox = new_machine("variable");
        let person = Person::default();
        let options = SetupOptions {
            installer: Some(sandbox.machine.root.join("home/Big Sur.iso")),
            key_file: None,
        };
        with_vars(&[(vars::DSMOS_KEY, key())], || {
            setup(person.front(&sandbox), options)
        })
        .unwrap();
        person.did_not_hear(key());
        sandbox.assert_no_key(&[&paths::installed_key()]);
        assert!(!sandbox.environments().contains(vars::DSMOS_KEY));
    }

    #[test]
    fn without_a_terminal_it_says_what_is_missing() {
        let sandbox = new_machine("no-terminal");
        let person = Person::default();
        let result = set_up(&sandbox, &person, SetupOptions::default());
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("Say where it is: `sugarplum setup PATH`.");

        let options = SetupOptions {
            installer: Some(sandbox.machine.root.join("home/Big Sur.iso")),
            key_file: None,
        };
        let person = Person::default();
        let result = set_up(&sandbox, &person, options.clone());
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("add `--dsmos-key-file FILE`, or set SUGARPLUM_SETUP_DSMOS_KEY.");

        let person = Person::default();
        let wrong = "x".repeat(64);
        let result = with_vars(&[(vars::DSMOS_KEY, &wrong)], || {
            setup(person.front(&sandbox), options)
        });
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("That key didn't work. It should be exactly 64 characters, so check that nothing was cut off when you copied it.");
        person.did_not_hear(&wrong);
        no_sudo(&sandbox);
    }

    #[test]
    fn a_wrong_answer_is_asked_for_again() {
        let sandbox = new_machine("again");
        let person = Person::new(&[
            "~/nowhere.iso",
            " ",
            "~/notes.txt",
            "~/Monterey.iso",
            "~/Big\\ Sur.iso",
            "~/Big Sur.iso",
            &key()[1..],
            key(),
        ]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        let said = person.text();
        assert_eq!(said.matches("asked: installer").count(), 6);
        assert_eq!(said.matches("asked: key").count(), 2);
        assert_eq!(said.matches("That key didn't work.").count(), 1);
        person.heard("That installer has macOS 12.0 (2B2). | Sugarplum needs macOS Big Sur 11.0");
        person.heard("it is something else");
        person.heard("There is no file at ");
    }

    #[test]
    fn a_stick_can_be_given_by_its_folder() {
        for answer in ["~/stick", "~/stick/Install macOS Big Sur.app"] {
            let sandbox = new_machine("stick");
            let image = "root/home/stick/Install macOS Big Sur.app/Contents/SharedSupport/SharedSupport.dmg";
            sandbox.write(image, "an installer");
            sandbox.write("root/home/stick/Other.app/file", "");
            let person = Person::new(&["~/", answer, key()]);
            set_up(&sandbox, &person, SetupOptions::default()).unwrap();
            person.heard("There is no macOS installer in ");
            person.heard("Sugarplum is ready");
        }
    }

    #[test]
    fn what_the_user_may_not_read_is_no_broken_download() {
        if rustix::process::geteuid().is_root() {
            // Root can read everything.
            return;
        }
        let sandbox = new_machine("unreadable");
        sandbox.write("root/home/closed.iso", "an installer");
        let closed = sandbox.machine.root.join("home/closed.iso");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let person = Person::new(&["~/closed.iso", "~/Big Sur.iso", key()]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("You aren't allowed to read ");
        person.heard("Copy it to your home folder");
        person.did_not_hear("download");
    }

    #[test]
    fn a_login_screen_that_does_not_run_needs_a_restart() {
        let sandbox = new_machine("login-screen-off");
        sandbox.set("is-active", "exit 3");
        let person = Person::new(&["~/Big Sur.iso", key()]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("Restart your computer, then choose Sugarplum");
    }

    #[test]
    fn whoever_gives_up_changes_nothing() {
        for (name, answers) in [("installer", &[][..]), ("key", &["~/Big Sur.iso"])] {
            let sandbox = new_machine(&format!("gives-up-{name}"));
            let person = Person::new(answers);
            let result = set_up(&sandbox, &person, SetupOptions::default());
            assert_eq!(result, Err(Unfinished::Interrupted));
            person.heard("Nothing was changed.");
            no_sudo(&sandbox);
        }
    }

    #[test]
    fn everything_current_needs_nothing() {
        let sandbox = installed_machine("current");
        for command in ["setup", "update"] {
            let person = Person::default();
            let result = if command == "setup" {
                set_up(&sandbox, &person, SetupOptions::default())
            } else {
                update(person.front(&sandbox))
            };
            assert_eq!(result, Ok(()));
            person.heard("Everything is up to date. There is nothing to do.");
        }
        no_sudo(&sandbox);
    }

    #[test]
    fn an_update_installs_the_new_package() {
        let sandbox = installed_machine("update");
        sandbox.write(
            "root/usr/lib/sugarplum/payload/bin/sugarplum-windowserver",
            "a newer compositor",
        );
        let person = Person::default();
        update(person.front(&sandbox)).unwrap();
        person.heard("Sugarplum is up to date");
        person.did_not_hear("asked");
        let calls = sandbox.calls();
        assert!(
            calls.contains(
                &"install.sh install --payload /usr/lib/sugarplum/payload --progress".to_owned()
            ),
            "{calls:?}"
        );
        let person = Person::default();
        update(person.front(&sandbox)).unwrap();
        person.heard("There is nothing to do.");
    }

    #[test]
    fn an_update_never_asks() {
        let sandbox = new_machine("update-first");
        let person = Person::new(&[]);
        assert_eq!(update(person.front(&sandbox)), Err(Unfinished::Failed));
        person.heard("isn't set up on this computer yet. | Run `sugarplum setup`");

        let sandbox = installed_machine("update-key");
        sandbox.write("root/etc/sugarplum/dsmos-key", "short");
        let person = Person::new(&[]);
        assert_eq!(update(person.front(&sandbox)), Err(Unfinished::Failed));
        person.heard("Your decryption key is missing or damaged. | Run `sugarplum setup`");
        person.did_not_hear("asked");
        no_sudo(&sandbox);
    }

    #[test]
    fn a_setup_asks_only_for_what_is_wrong() {
        let sandbox = installed_machine("repair-key");
        sandbox.write("root/etc/sugarplum/dsmos-key", "short");
        let person = Person::new(&[key()]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.did_not_hear("asked: installer");

        let sandbox = installed_machine("repair-apple");
        sandbox.write("root/opt/sugarplum/apple/20G1443/tools/tool", "damaged");
        sandbox.write(
            "root/opt/sugarplum/apple/20G1443/dyld/dyld_shared_cache_x86_64",
            "A CACHE",
        );
        // What is there besides Apple's files does no harm.
        sandbox.write("root/opt/sugarplum/apple/20G1443/tools/other", "?");
        let person = Person::new(&["~/Big Sur.iso"]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.did_not_hear("asked: key");
        let person = Person::new(&[]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("There is nothing to do.");
    }

    #[test]
    fn a_setup_repairs_damaged_system_files() {
        let sandbox = installed_machine("repair-image");
        // As long as install.sh was not told to repair it.
        let verify = r#"echo "progress 1 2"
    if [[ -e $here/set/damaged ]]; then echo 'lib/a: has another content'; exit 1; fi"#;
        sandbox.set("image-verify", verify);
        sandbox.set("damaged", "");
        let install = r#"if [[ " $* " == *" --repair "* ]]; then rm "$here/set/damaged"; fi"#;
        sandbox.set("install", install);

        // An update does not read the image.
        let person = Person::default();
        update(person.front(&sandbox)).unwrap();
        person.heard("There is nothing to do.");
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Err(Unfinished::Failed));
        person.heard("Problem: Some of the system files were changed or damaged. | Run `sugarplum setup`. It repairs them.");

        // It needs neither the installer nor the key.
        let person = Person::default();
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("Warning: Some of the system files were changed or damaged, so this repairs them (lib/a: has another content).");
        person.heard("Item: Repair the system files in /opt/sugarplum");
        person.heard("Sugarplum is ready");
        let expected =
            "install.sh install --payload /usr/lib/sugarplum/payload --repair --progress";
        let calls = sandbox.calls();
        assert!(calls.contains(&expected.to_owned()), "{calls:?}");

        let person = Person::default();
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("There is nothing to do.");
    }

    #[test]
    fn what_can_not_work_is_refused_before_anything_is_asked() {
        let refused = |name: &str, change: &dyn Fn(&mut Sandbox), expected: &str| {
            let mut sandbox = new_machine(&format!("refused-{name}"));
            change(&mut sandbox);
            let person = Person::new(&["~/Big Sur.iso", key()]);
            let result = set_up(&sandbox, &person, SetupOptions::default());
            assert_eq!(result, Err(Unfinished::Failed), "{name}");
            person.heard(expected);
            person.did_not_hear("asked");
            no_sudo(&sandbox);
        };
        refused(
            "system",
            &|sandbox| {
                sandbox.write(
                    "root/etc/os-release",
                    "ID=fedora\nVERSION_ID=43\nPRETTY_NAME=\"Fedora Linux 43\"\n",
                );
            },
            "Sugarplum needs Debian 13, and this computer has Fedora Linux 43.",
        );
        refused(
            "processor",
            &|sandbox| sandbox.machine.architecture = "aarch64".into(),
            "this one is aarch64",
        );
        refused(
            "systemd",
            &|sandbox| fs::remove_dir(sandbox.machine.at(&paths::systemd_dir())).unwrap(),
            "needs systemd",
        );
        refused(
            "package",
            &|sandbox| {
                let package = sandbox.machine.at(&paths::package_payload());
                fs::remove_file(package.join("darling/darling.tar.zst")).unwrap();
            },
            "Parts of the Sugarplum package are missing.",
        );
        refused(
            "session",
            &|sandbox| sandbox.set("in-use", "exit 3"),
            "Somebody is using Sugarplum right now.",
        );
        refused(
            "space",
            &|sandbox| {
                // It has no contents, and says that it has.
                let archive = sandbox
                    .machine
                    .at(&paths::package_payload())
                    .join("darling/darling.tar.zst");
                let file = fs::File::create(archive).unwrap();
                file.set_len(4 << 40).unwrap();
            },
            "There isn't enough space",
        );
        refused(
            "silent-systemd",
            &|sandbox| sandbox.machine.search_path = "/nowhere".into(),
            "systemd doesn't answer.",
        );
    }

    #[test]
    fn without_sudo_it_says_what_to_run() {
        let mut sandbox = new_machine("no-sudo");
        sandbox.machine.search_path = "/nowhere".into();
        let person = Person::default();
        let front = person.front(&sandbox);
        assert_eq!(front.check_sudo("update"), Err(Unfinished::Failed));
        person.heard("Run it as root instead: `su -c 'sugarplum update'`.");
        sandbox.machine.is_root = true;
        assert_eq!(person.front(&sandbox).check_sudo("update"), Ok(()));
    }

    #[test]
    fn another_login_screen_or_none_is_only_a_warning() {
        let sandbox = new_machine("other-login-screen");
        let unit = sandbox.machine.at(&paths::display_manager());
        fs::remove_file(&unit).unwrap();
        symlink("/usr/lib/systemd/system/gdm.service", &unit).unwrap();
        let person = Person::new(&["~/Big Sur.iso", key()]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("Warning: Your login screen is gdm.");
        person.heard("Log out, then choose Sugarplum");

        let sandbox = new_machine("no-login-screen");
        fs::remove_file(sandbox.machine.at(&paths::display_manager())).unwrap();
        let person = Person::new(&["~/Big Sur.iso", key()]);
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("Warning: This computer has no login screen");
        person.heard("Install a login screen and restart your computer, then choose Sugarplum");
    }

    #[test]
    fn a_wrong_password_changes_nothing() {
        let sandbox = new_machine("password");
        sandbox.set(
            "sudo",
            "echo 'sudo: 3 incorrect password attempts' >&2; exit 1",
        );
        let person = Person::new(&["~/Big Sur.iso", key()]);
        let result = set_up(&sandbox, &person, SetupOptions::default());
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("Nothing was changed, because this didn't get to run as root.");
        sandbox.assert_no_key(&[]);
    }

    #[test]
    fn each_failure_has_a_text_of_its_own() {
        let mut texts = Vec::new();
        for exit in [1, 2, 3, 4, 5, 6, 7, 8, 9, 143] {
            let sandbox = new_machine(&format!("fails-{exit}"));
            sandbox.set(
                "install",
                &format!("echo 'install.sh: too bad' >&2; exit {exit}"),
            );
            let person = Person::new(&["~/Big Sur.iso", key()]);
            let result = set_up(&sandbox, &person, SetupOptions::default());
            assert_eq!(result, Err(Unfinished::Failed));
            person.heard("\nDetail: too bad");
            let text = person.text();
            let problem = text.lines().find(|line| line.starts_with("Problem"));
            texts.push(problem.unwrap().to_owned());
            sandbox.assert_no_key(&[]);
        }
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), 10);
    }

    #[test]
    fn ctrl_c_only_stops_watching_and_a_second_setup_goes_on_with_it() {
        let sandbox = new_machine("watch");
        let wait = "while [[ ! -e $here/go ]]; do sleep 0.1; done\n";
        sandbox.set("unpack", &format!("{wait}{}", UNPACK));
        let mut person = Person::new(&["~/Big Sur.iso", key()]);
        person.interrupts_at = Some("Unpacking macOS's files");
        let result = set_up(&sandbox, &person, SetupOptions::default());
        assert_eq!(result, Err(Unfinished::Interrupted));
        person.heard(
            "The setup goes on in the background. Run `sugarplum setup` to see how far it is.",
        );

        for result in [
            rollback(Person::default().front(&sandbox), true),
            uninstall(Person::default().front(&sandbox), true),
        ] {
            assert_eq!(result, Err(Unfinished::Failed));
        }

        let person = Person::default();
        sandbox.write("go", "");
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("A setup is running already.");
        person.heard("Begin: Unpacking macOS's files");
        person.heard("Sugarplum is ready");
        let calls = sandbox.calls();
        let sudo = calls.iter().filter(|call| call.starts_with("sudo"));
        assert_eq!(sudo.count(), 1);
    }

    #[test]
    fn a_setup_that_vanishes_is_noticed() {
        let sandbox = new_machine("vanishes");
        // It never runs, and so writes nothing.
        sandbox.set("start", "");
        let person = Person::new(&["~/Big Sur.iso", key()]);
        let result = set_up(&sandbox, &person, SetupOptions::default());
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("It was stopped before it was done.");
    }

    #[test]
    fn a_closed_image_is_repaired() {
        let sandbox = installed_machine("closed-image");
        let image = sandbox.machine.at(&paths::current_image());
        fs::set_permissions(&image, fs::Permissions::from_mode(0o700)).unwrap();
        sandbox.set("install", "chmod 755 \"$here/root/opt/sugarplum/current\"");
        let person = Person::default();
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();
        person.heard("Sugarplum is ready");
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
    }

    #[test]
    fn leftovers_are_no_reason_to_refuse_for_lack_of_space() {
        for path in [
            "setup/apple.partial/dyld/file",
            "payload.new-abcdef/file",
            "apple/20G1443.new-abcdef/file",
            "images/0123456789abcdef.new-abcdef/file",
            "images/fedcba9876543210/file",
        ] {
            let sandbox = new_machine("space-rest");
            sandbox.write(&format!("root/opt/sugarplum/{path}"), "?");
            // It has no contents, and says that it has.
            let archive = "root/usr/lib/sugarplum/payload/darling/darling.tar.zst";
            let archive = sandbox.machine.root.parent().unwrap().join(archive);
            fs::File::create(archive).unwrap().set_len(4 << 40).unwrap();
            let person = Person::new(&["~/Big Sur.iso", key()]);
            let result = set_up(&sandbox, &person, SetupOptions::default());
            assert_eq!(result, Err(Unfinished::Failed));
            person.heard("Warning: There may not be enough space");
            // Root has looked again.
            person.heard("Problem: The disk is full.");
            person.heard("Detail: it needs ");
            let calls = sandbox.calls();
            assert!(calls.contains(&"install.sh tidy --progress".to_owned()));
        }
    }

    #[test]
    fn an_installer_that_root_can_not_read_has_to_be_copied() {
        if rustix::process::geteuid().is_root() {
            // Root can read everything here.
            return;
        }
        let sandbox = new_machine("unreadable");
        let start = format!("chmod 0 \"$here/root/home/Big Sur.iso\"\n{}", RUN_SERVICE);
        sandbox.set("start", &start);
        let person = Person::new(&["~/Big Sur.iso", key()]);
        let result = set_up(&sandbox, &person, SetupOptions::default());
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("Copy it to a folder on a disk of this computer");
        person.did_not_hear("download");
    }

    #[test]
    fn an_interrupted_start_says_what_is_true() {
        let quiet = "shift\n\"$@\" > /dev/null\ntouch \"$here/started\"\nsleep 0.5\nexit 1";
        let wait = "while [[ ! -e $here/go ]]; do sleep 0.1; done\n";
        // The service has begun, but what sudo ran could not say so any more.
        let sandbox = new_machine("start-interrupted");
        sandbox.set("sudo", quiet);
        sandbox.set("unpack", &format!("{wait}{}", UNPACK));
        let person = Person::new(&["~/Big Sur.iso", key()]);
        let result = thread::scope(|scope| {
            scope.spawn(|| {
                let started = sandbox.machine.root.with_file_name("started");
                for _ in 0..600 {
                    if started.exists() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                person.interrupted.store(true, Ordering::Relaxed);
            });
            set_up(&sandbox, &person, SetupOptions::default())
        });
        assert_eq!(result, Err(Unfinished::Interrupted));
        person.heard("The setup goes on in the background.");
        person.did_not_hear("Nothing was changed");
        sandbox.write("go", "");
        let person = Person::default();
        set_up(&sandbox, &person, SetupOptions::default()).unwrap();

        // Without Ctrl-C it just goes on.
        let sandbox = new_machine("start-silent");
        sandbox.set("sudo", quiet);
        sandbox.set("unpack", &format!("{wait}{}", UNPACK));
        let person = Person::new(&["~/Big Sur.iso", key()]);
        thread::scope(|scope| {
            scope.spawn(|| {
                // The service must not be over before it was seen running.
                for _ in 0..600 {
                    if person.text().contains("Begin: Unpacking") {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                sandbox.write("go", "");
            });
            set_up(&sandbox, &person, SetupOptions::default())
        })
        .unwrap();
        person.heard("Sugarplum is ready");
    }
}
