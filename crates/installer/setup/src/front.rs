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
use crate::source::{Source, on_one_line, shell_word};
use crate::start::{MAX_INPUT, Request, is_running};
use crate::versions::VersionName;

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
#[derive(PartialEq, Eq)]
enum Mode {
    Setup,
    /// This also says where our files come from. For `setup` that is always the package.
    Update(Source),
}

impl Mode {
    /// The command as the user can run it again, without the name of the program.
    fn command(&self) -> String {
        match self {
            Self::Setup => "setup".to_owned(),
            Self::Update(source) => source.update_command(),
        }
    }

    const fn source(&self) -> &Source {
        match self {
            Self::Setup => &Source::Package,
            Self::Update(source) => source,
        }
    }

    /// Whether it goes on with a setup that somebody else has started. That one can install a development version, so in the end this looks
    /// at what is installed then. A development version follows none, since the others install something else nearly always.
    const fn can_follow(&self) -> bool {
        !self.source().is_development()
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
    /// Whether nothing is wrong but what the files say about where they came from. That is one line.
    has_only_other_origin: bool,
    /// Everything else, by what it is.
    others: [(&'static str, Finding); 5],
}

/// Installs Sugarplum, or repairs what is not as it should be.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn setup(front: Front<'_>, options: SetupOptions) -> Result<(), Unfinished> {
    front.face.say(Tone::Title, "Setting up Sugarplum");
    front.install(&Mode::Setup, options)
}

/// A development version to install.
#[derive(Clone, Debug)]
pub struct Development {
    /// It has to have all files that the package has in `/usr/lib/sugarplum/payload`. A script in it runs as root.
    pub folder: PathBuf,
    /// What the installed version is called. Another name is always another version.
    pub name: Option<VersionName>,
}

/// Installs the files of a new package, or a development version. It never asks for the installer or the key.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn update(front: Front<'_>, development: Option<Development>) -> Result<(), Unfinished> {
    front.face.say(Tone::Title, "Updating Sugarplum");
    let source = development.map_or(Source::Package, |Development { folder, name }| {
        Source::folder(&folder, name)
    });
    if let Source::Folder { folder, .. } = &source
        && folder.as_ref().is_relative()
    {
        return front.fail(&Problem::new(
            "The folder after `--from` has to be a full path, which begins with a slash.",
            "Give the full path, for example `sugarplum update --from /home/me/payload`.",
        ));
    }
    front.install(&Mode::Update(source), SetupOptions::default())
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

    fn install(&self, mode: &Mode, options: SetupOptions) -> Result<(), Unfinished> {
        let source = mode.source();
        let command = mode.command();
        let system = match computer::check(self.machine) {
            Ok(system) => system,
            Err(problem) => return self.fail(&problem),
        };
        if self.is_setup_running()? {
            if !mode.can_follow() {
                return self.fail(&Problem::of(Code::Locked, &command));
            }
            self.face.say(
                Tone::Plain,
                "A setup is running already. This is how far it is:",
            );
            return self.watch(mode, false);
        }
        self.check_source(source)?;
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
            has_only_other_origin,
            others,
        } = self.look(mode)?;
        if apple.is_right() && key.is_right() && others.iter().all(|(_, other)| other.is_right()) {
            self.face.say(
                Tone::Good,
                "Everything is up to date. There is nothing to do.",
            );
            if inspect::needs_restart(self.machine, &source.payload()) {
                self.say_what_is_next(source);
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
        if *mode != Mode::Setup && !(apple.is_right() && key.is_right()) {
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
        let space = if has_only_other_origin {
            String::new()
        } else {
            self.check_space(!apple.is_right(), makes_image, mode)?
        };
        self.check_sudo(&command)?;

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

        self.say_the_plan(
            source,
            installer.is_some(),
            key.is_some(),
            is_damaged,
            &space,
        );
        // With its full size from the start, as growing would leave parts of the key in memory.
        let mut input = Zeroizing::new(Vec::with_capacity(MAX_INPUT));
        let key = key.as_ref().map(|key| key.as_bytes());
        let mut request = Request::new(installer);
        // An update has not looked for that.
        if *mode == Mode::Setup {
            request = request.with_repair();
        }
        if let Source::Folder { folder, name } = source {
            request = request.with_folder(folder.clone().into_path_buf(), name.clone());
        }
        if let Err(error) = request.send(key, &mut *input) {
            let problem = if source.is_development() {
                let next = "Rename it, or move it to another place, so that its path has only usual characters.";
                Problem::new("The path of the folder can't be used.", next)
            } else {
                let next = "Move the installer to a folder whose name has only usual characters.";
                Problem::new("The path of the installer can't be used.", next)
            };
            return self.fail(&problem.because(error.to_string()));
        }
        let started = as_root(self.machine, &[START], Some(&input), &mut |event| {
            self.show(event);
        });
        drop(input);
        // Not if it can be that of somebody else.
        let mut is_own = true;
        let started = match started {
            // It was ended before it could say so, but the service has begun.
            Ok(None) if self.is_setup_running()? => {
                is_own = false;
                if mode.can_follow() {
                    Outcome::ok()
                } else {
                    let text = "a setup runs, but it can't be told whether it is this one";
                    Outcome::failure(Code::Locked, text)
                }
            }
            started => self.outcome_of(started, &command)?,
        };
        match started.code {
            Code::Ok => {}
            // Somebody else was faster.
            Code::Locked if mode.can_follow() && self.is_setup_running()? => is_own = false,
            Code::Stopped if self.is_interrupted() => return self.nothing_changed(),
            _ => return self.fail(&problem_of(&started, &command)),
        }
        self.watch(mode, is_own)
    }

    pub(crate) fn is_setup_running(&self) -> Result<bool, Unfinished> {
        is_running(self.machine).or_else(|error| {
            let next = "Restart the computer and try again.";
            self.fail(&Problem::new("systemd doesn't answer.", next).because(error.to_string()))
        })
    }

    /// Whether the package is complete enough to say anything.
    pub(crate) fn check_package(&self) -> Result<(), Unfinished> {
        self.check_source(&Source::Package)
    }

    fn check_source(&self, source: &Source) -> Result<(), Unfinished> {
        let files = Source::needed_files(&source.payload()).map(|file| self.machine.at(&file));
        let Some(missing) = files.iter().find(|file| !file.is_file()) else {
            return Ok(());
        };
        let problem = match source {
            Source::Package => Problem::new(
                "Parts of the Sugarplum package are missing.",
                "Install the package again with apt, then try once more.",
            ),
            Source::Folder { folder, .. } if !self.machine.at(folder).is_dir() => {
                return self.fail(&Problem::new(
                    format!("There is no folder at {}.", on_one_line(folder.as_ref())),
                    "Check the path after `--from`.",
                ));
            }
            Source::Folder { folder, .. } => Problem::new(
                format!(
                    "{} doesn't have all of Sugarplum's files.",
                    on_one_line(folder.as_ref())
                ),
                "Give a folder with everything that the package has in /usr/lib/sugarplum/payload.",
            ),
        };
        self.fail(&problem.because(format!("{} is missing", on_one_line(missing))))
    }

    fn look(&self, mode: &Mode) -> Result<Installed, Unfinished> {
        self.face.begin("Checking what is here already");
        let apple = inspect::apple(self.machine, self.face, self.interrupted);
        let Ok(apple) = apple else {
            self.face.end(End::Left);
            return self.nothing_changed();
        };
        let key = inspect::key(self.machine);
        let source = mode.source();
        let files = inspect::files(self.machine, source);
        let origin = inspect::origin(self.machine, source);
        let version = inspect::version(self.machine, source);
        // Without these it is clear that they have to be installed.
        let image = if apple.is_right() && files.is_right() {
            match inspect::is_complete(self.machine) {
                Finding::Right => inspect::image(self.machine, source),
                finding => finding,
            }
        } else {
            Finding::Missing
        };
        let login = inspect::login(self.machine, &source.payload());
        self.face.end(End::Done);
        let (image, is_damaged) = if image.is_right() && *mode == Mode::Setup {
            self.face.begin("Checking the system files");
            let image = paths::current_image();
            let contents =
                inspect::image_contents(self.machine, &source.payload(), &image, self.face);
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
        let has_only_other_origin = !origin.is_right()
            && [&apple, &key, &files, &version, &image, &login]
                .iter()
                .all(|finding| finding.is_right());
        Ok(Installed {
            apple,
            key,
            has_only_other_origin,
            makes_image: files.is_right() && !image.is_right(),
            is_damaged,
            others: [
                ("Sugarplum's own files", files),
                ("The notes about these files", origin),
                ("The version", version),
                ("The system files", image),
                ("The login screen's files", login),
            ],
        })
    }

    /// Without root only the user's own session can be seen. For others `install.sh` refuses later.
    fn refuse_own_session(&self, mode: &Mode) -> Result<(), Unfinished> {
        let script = self
            .machine
            .at(&paths::install_script(&mode.source().payload()));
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
            Ok(Code::Session) => self.fail(&Problem::of(Code::Session, &mode.command())),
            _ => Ok(()),
        }
    }

    /// What it takes, for people.
    fn check_space(
        &self,
        has_installer: bool,
        makes_image: bool,
        mode: &Mode,
    ) -> Result<String, Unfinished> {
        let needed =
            computer::needed_space(self.machine, mode.source(), has_installer, makes_image);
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
        // With an installer, its files need their place before install.sh runs.
        if free < needed && !has_installer && computer::has_spare_versions(self.machine) {
            self.face.say(
                Tone::Warning,
                &format!(
                    "There may not be enough space: Sugarplum needs {} in /opt, and {} are free. But there are older versions that are neither in use nor the one before. This removes them if it has to, and stops if it is still too little.",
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
                    mode.command()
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

    fn say_the_plan(
        &self,
        source: &Source,
        has_installer: bool,
        has_key: bool,
        is_damaged: bool,
        space: &str,
    ) {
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
        } else if let Source::Folder { folder, name } = source {
            let folder = on_one_line(folder.as_ref());
            let name = name
                .as_ref()
                .map_or_else(String::new, |name| format!(" {name}"));
            let text =
                format!("Install the development version{name} from {folder} in /opt/sugarplum");
            say(Tone::Item, &text);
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
            format!(
                "Run it as root instead: `su -c {}`.",
                shell_word(&format!("sugarplum {command}"))
            ),
        ))
    }

    /// What a part that ran as root has said.
    pub(crate) fn outcome_of(
        &self,
        outcome: io::Result<Option<Outcome>>,
        command: &str,
    ) -> Result<Outcome, Unfinished> {
        match outcome {
            Ok(Some(outcome)) => Ok(outcome),
            Ok(None) if self.is_interrupted() => self.nothing_changed(),
            Ok(None) => self.fail(&Problem::new(
                "Nothing was changed, because this didn't get to run as root.",
                format!("Check your password, and that your account may use `sudo`. Then run `sugarplum {command}` again."),
            )),
            Err(error) => self.fail(&Problem::of(Code::Failed, command).because(error.to_string())),
        }
    }

    pub(crate) fn show(&self, event: &Event) {
        match event {
            Event::Step { step } => self.face.begin(label(*step)),
            Event::Progress { done, total } => self.face.progress(*done, *total),
            Event::Start { .. } | Event::Result(_) | Event::Unknown => {}
        }
    }

    /// Shows how far the service is, until it ends or the user presses Ctrl-C. `is_own` says that this command has started it.
    fn watch(&self, mode: &Mode, is_own: bool) -> Result<(), Unfinished> {
        let outcome = follow(self.machine, self.interrupted, &mut |event| {
            self.show(event)
        });
        match outcome {
            Ok(None) => {
                self.face.end(End::Left);
                self.face.say(
                    Tone::Plain,
                    if mode.can_follow() {
                        "The setup goes on in the background. Run `sugarplum setup` to see how far it is."
                    } else {
                        "The update goes on in the background. Run `sugarplum doctor` in a few minutes to see whether it worked."
                    },
                );
                Err(Unfinished::Interrupted)
            }
            Ok(Some(outcome)) if outcome.code == Code::Ok => {
                self.face.end(End::Done);
                if !is_own {
                    self.check_what_another_installed(mode)?;
                }
                self.face.say(
                    Tone::Title,
                    match mode {
                        Mode::Setup => "Sugarplum is ready",
                        Mode::Update(Source::Package) => "Sugarplum is up to date",
                        Mode::Update(Source::Folder { .. }) => {
                            "The development version is installed"
                        }
                    },
                );
                self.say_what_is_next(mode.source());
                Ok(())
            }
            Ok(Some(outcome)) => {
                self.face.end(End::Failed);
                self.fail(&problem_of(&outcome, &mode.command()))
            }
            Err(error) => {
                self.face.end(End::Failed);
                let next = if mode.can_follow() {
                    "It may still be running. Run `sugarplum setup` in a minute to see how it went."
                } else {
                    "It may still be running. Run `sugarplum doctor` in a few minutes to see whether it worked."
                };
                let problem = Problem::new("The progress of the setup can't be read.", next);
                self.fail(&problem.because(error.to_string()))
            }
        }
    }

    /// A setup that somebody else has started ended well, but it can have installed another version than this command would.
    fn check_what_another_installed(&self, mode: &Mode) -> Result<(), Unfinished> {
        let source = mode.source();
        self.face.begin("Checking what was installed");
        let files = inspect::files(self.machine, source);
        let origin = inspect::origin(self.machine, source);
        let version = inspect::version(self.machine, source);
        self.face.end(End::Left);
        let Some(wrong) = [files, origin, version]
            .into_iter()
            .find(|found| !found.is_right())
        else {
            return Ok(());
        };
        let next = format!(
            "Run `sugarplum {}` again to install this one.",
            mode.command()
        );
        let problem = Problem::new(
            "Another version of Sugarplum was installed meanwhile.",
            next,
        );
        self.fail(&problem.because(wrong.why()))
    }

    fn say_what_is_next(&self, source: &Source) {
        let first = if computer::login_screen(self.machine) == LoginScreen::Missing {
            "Install a login screen and restart your computer"
        } else if !computer::is_login_screen_running(self.machine)
            || inspect::needs_restart(self.machine, &source.payload())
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
        INSTALL, Person, RUN_SERVICE, Sandbox, UNPACK, add_version, installed_machine, key,
        new_machine, no_sudo, set_up,
    };
    use crate::{doctor, rollback, uninstall};

    fn development(folder: &str) -> Development {
        Development {
            folder: folder.into(),
            name: None,
        }
    }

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
                update(person.front(&sandbox), None)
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
        update(person.front(&sandbox), None).unwrap();
        person.heard("Sugarplum is up to date");
        person.heard("There is enough space");
        person.did_not_hear("asked");
        let calls = sandbox.calls();
        assert!(
            calls.contains(
                &"install.sh install --payload /usr/lib/sugarplum/payload --progress".to_owned()
            ),
            "{calls:?}"
        );
        let person = Person::default();
        update(person.front(&sandbox), None).unwrap();
        person.heard("There is nothing to do.");
    }

    /// `sugarplum update --from FOLDER`, and what was said.
    fn update_from(sandbox: &Sandbox, folder: &str) -> (Result<(), Unfinished>, Person) {
        let person = Person::default();
        let result = update(person.front(sandbox), Some(development(folder)));
        (result, person)
    }

    #[test]
    fn a_development_version_comes_from_its_folder() {
        let sandbox = installed_machine("from");
        sandbox.copy_package("/home/a build");
        let compositor = "root/home/a build/bin/sugarplum-windowserver";
        sandbox.write(compositor, "a compositor to try");
        // Nothing of the package has a part in it.
        let package = sandbox.machine.at(&paths::package_payload());
        let kept = package.with_file_name("kept");
        fs::rename(&package, &kept).unwrap();
        let (result, person) = update_from(&sandbox, "/home/a build");
        assert_eq!(result, Ok(()), "{}", person.text());
        person.heard("Item: Install the development version from /home/a build in /opt/sugarplum");
        person.heard("Title: The development version is installed\nPlain: Log out, then choose");
        let calls = sandbox.calls();
        let install = "install.sh install --payload /home/a build --development --progress";
        assert!(calls.contains(&install.to_owned()), "{calls:?}");
        let installed = paths::payload_windowserver(&paths::installed_payload());
        assert_eq!(sandbox.read(&installed), "a compositor to try");
        // The same again, also under another spelling of its name.
        for folder in ["/home/a build", "/home/a build/"] {
            let (result, person) = update_from(&sandbox, folder);
            assert_eq!(result, Ok(()), "{}", person.text());
            person.heard("There is nothing to do.");
        }

        fs::rename(&kept, &package).unwrap();
        let person = Person::default();
        update(person.front(&sandbox), None).unwrap();
        person.heard("Sugarplum is up to date");
        assert_eq!(sandbox.read(&installed), "the compositor");
        assert_eq!(inspect::development(&sandbox.machine), None);
    }

    #[test]
    fn a_name_is_a_part_of_what_is_installed() {
        let sandbox = installed_machine("name");
        sandbox.copy_package("/home/build");
        let update = |name: Option<&str>| {
            let person = Person::default();
            let what = Development {
                folder: "/home/build".into(),
                name: name.map(|name| name.parse().unwrap()),
            };
            let result = update(person.front(&sandbox), Some(what));
            assert_eq!(result, Ok(()), "{}", person.text());
            person
        };
        let name = || {
            let file = paths::version_name(&paths::installed_payload());
            fs::read_to_string(sandbox.machine.at(&file)).ok()
        };
        for (given, named, arguments) in [
            (Some("issue-1"), " issue-1", "--name issue-1 "),
            (Some("issue-2"), " issue-2", "--name issue-2 "),
            (None, "", ""),
        ] {
            let person = update(given);
            person.heard(&format!(
                "Install the development version{named} from /home/build in"
            ));
            assert_eq!(name(), given.map(|name| format!("{name}\n")));
            let calls = sandbox.calls();
            let install = format!(
                "install.sh install --payload /home/build --development {arguments}--progress"
            );
            assert!(calls.contains(&install), "{calls:?}");
            update(given).heard("There is nothing to do.");
            sandbox.forget_calls();
        }
        // The same files, but only for now.
        let target = fs::read_link(sandbox.machine.at(&paths::installed_payload())).unwrap();
        symlink(target, sandbox.machine.at(&paths::chosen_payload())).unwrap();
        update(None).heard("Title: The development version is installed");
        update(None).heard("There is nothing to do.");
    }

    #[test]
    fn older_versions_make_room() {
        let sandbox = installed_machine("space-versions");
        // It has no contents, and says that it has.
        let archive = "usr/lib/sugarplum/payload/darling/darling.tar.zst";
        fs::File::create(sandbox.machine.root.join(archive))
            .unwrap()
            .set_len(4 << 40)
            .unwrap();
        let person = Person::default();
        let result = update(person.front(&sandbox), None);
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("There isn't enough space");
        add_version(&sandbox, "00000000000a", "aaaaaaaaaaaaaaaa", Some("one"), 0);
        sandbox.set("install", "echo 'install.sh: too little' >&2; exit 7");
        let person = Person::default();
        let result = update(person.front(&sandbox), None);
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("But there are older versions");
        person.heard("Problem: The disk is full.");
    }

    #[test]
    fn where_the_files_are_from_is_a_part_of_what_is_installed() {
        let sandbox = installed_machine("from-same");
        sandbox.copy_package("/home/one");
        // As in a copy of installed files.
        sandbox.write("root/home/one/image-id", "fedcba9876543210\n");
        sandbox.write("root/home/one/development", "/home/me/build\n");
        sandbox.copy_package("/home/two");
        let origin = || {
            let folder = inspect::development(&sandbox.machine)?;
            let root = sandbox.machine.root.to_str().unwrap();
            Some(folder.strip_prefix(root).unwrap().to_owned())
        };
        for folder in ["/home/one", "/home/two"] {
            for expected in ["The development version is installed", "nothing to do"] {
                let (result, person) = update_from(&sandbox, folder);
                assert_eq!(result, Ok(()), "{}", person.text());
                person.heard(expected);
                // One line needs none.
                person.did_not_hear("space");
                assert_eq!(origin().as_deref(), Some(folder));
            }
        }
        for is_setup in [false, true] {
            update_from(&sandbox, "/home/one").0.unwrap();
            for expected in ["Title: Sugarplum is ", "nothing to do"] {
                let person = Person::default();
                if is_setup {
                    set_up(&sandbox, &person, SetupOptions::default()).unwrap();
                } else {
                    update(person.front(&sandbox), None).unwrap();
                }
                person.heard(expected);
                assert_eq!(origin(), None);
            }
        }
    }

    #[test]
    fn a_folder_that_can_not_be_installed_is_refused() {
        let sandbox = installed_machine("from-refused");
        sandbox.copy_package("/home/half");
        fs::remove_file(
            sandbox
                .machine
                .root
                .join("home/half/darling/darling.tar.zst"),
        )
        .unwrap();
        for (folder, expected) in [
            ("home/half", "has to be a full path"),
            ("", "has to be a full path"),
            ("/home/no\nwhere", "There is no folder at /home/no?where."),
            ("/home/notes.txt", "There is no folder at /home/notes.txt."),
            (
                "/home/half",
                "/home/half doesn't have all of Sugarplum's files. | Give a folder with",
            ),
        ] {
            let (result, person) = update_from(&sandbox, folder);
            assert_eq!(result, Err(Unfinished::Failed), "{folder}");
            person.heard(expected);
            person.did_not_hear(" apt");
        }
        no_sudo(&sandbox);

        // It asks for nothing either.
        let sandbox = new_machine("from-first");
        sandbox.copy_package("/home/build");
        let (result, person) = update_from(&sandbox, "/home/build");
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("isn't set up on this computer yet. | Run `sugarplum setup`");
        let sandbox = installed_machine("from-key");
        sandbox.copy_package("/home/build");
        fs::remove_file(sandbox.machine.at(&paths::installed_key())).unwrap();
        let (result, person) = update_from(&sandbox, "/home/build");
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("Your decryption key is missing or damaged. | Run `sugarplum setup`");
        no_sudo(&sandbox);
    }

    #[test]
    fn a_development_version_never_follows_another_setup() {
        let again =
            "Wait until that is done, then run `sugarplum update --from '/home/a build'` again.";
        let locked = r#"echo '{"version":1,"type":"result","code":"locked","text":"a setup is running already"}'"#;
        for (name, sudo) in [
            ("before", None),
            // Somebody was faster.
            ("meanwhile", Some(locked)),
            // It can't say who was.
            ("silent", Some("")),
        ] {
            let sandbox = installed_machine(&format!("from-locked-{name}"));
            sandbox.copy_package("/home/a build");
            match sudo {
                None => sandbox.set("state", "active"),
                Some(answer) => sandbox.set(
                    "sudo",
                    &format!("echo active > \"$here/set/state\"\n{answer}\nexit 1"),
                ),
            }
            let (result, person) = update_from(&sandbox, "/home/a build");
            assert_eq!(result, Err(Unfinished::Failed), "{name}");
            person.heard("Problem: Sugarplum is busy");
            person.heard(again);
            person.did_not_hear("is installed");
        }
    }

    /// `sugarplum setup` or a plain `sugarplum update`, for somebody who can't be asked.
    fn run_plain(sandbox: &Sandbox, command: &str, person: &Person) -> Result<(), Unfinished> {
        if command == "setup" {
            set_up(sandbox, person, SetupOptions::default())
        } else {
            update(person.front(sandbox), None)
        }
    }

    /// The setup that they followed has installed something else.
    #[track_caller]
    fn is_another_version(result: Result<(), Unfinished>, person: &Person, command: &str) {
        assert_eq!(result, Err(Unfinished::Failed), "{}", person.text());
        person.heard("Problem: Another version of Sugarplum was installed meanwhile.");
        person.heard(&format!("| Run `sugarplum {command}` again"));
        person.did_not_hear("Title: Sugarplum is ");
    }

    #[test]
    fn whoever_follows_a_development_version_does_not_have_the_package() {
        for command in ["setup", "update"] {
            let sandbox = installed_machine(&format!("follow-{command}"));
            sandbox.copy_package("/home/build");
            let wait = "while [[ ! -e $here/go ]]; do sleep 0.1; done\n";
            sandbox.set("install", &format!("{wait}{INSTALL}"));
            let mut first = Person::default();
            first.interrupts_at = Some("Checking that nobody is using Sugarplum");
            let result = update(first.front(&sandbox), Some(development("/home/build")));
            assert_eq!(result, Err(Unfinished::Interrupted), "{}", first.text());

            let person = Person::default();
            let result = thread::scope(|scope| {
                scope.spawn(|| {
                    // The service must not be over before it was seen running.
                    for _ in 0..600 {
                        if person.text().contains("A setup is running already.") {
                            break;
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                    sandbox.write("go", "");
                });
                run_plain(&sandbox, command, &person)
            });
            is_another_version(result, &person, command);
            while person.front(&sandbox).is_setup_running().unwrap() {
                thread::sleep(Duration::from_millis(20));
            }
            // As it says.
            let person = Person::default();
            assert_eq!(run_plain(&sandbox, command, &person), Ok(()));
            assert_eq!(inspect::development(&sandbox.machine), None);
        }
    }

    #[test]
    fn what_a_faster_setup_has_installed_is_looked_at() {
        let locked = r#"echo '{"version":1,"type":"result","code":"locked","text":""}'"#;
        let of_package = "cp \"$here/root/usr/lib/sugarplum/payload/bin/sugarplum-windowserver\" \"$here/root/opt/sugarplum/payload/bin\"";
        let mark = "echo /home/build > \"$here/root/opt/sugarplum/payload/development\"";
        for (name, installs, is_right) in [
            ("same", of_package.to_owned(), true),
            ("files", String::new(), false),
            ("origin", format!("{of_package}\n{mark}"), false),
        ] {
            // Without an answer it can't be told whose setup it is.
            for (how, answer) in [("locked", locked), ("silent", "")] {
                for command in ["setup", "update"] {
                    let sandbox = installed_machine(&format!("faster-{name}-{how}-{command}"));
                    let compositor = "root/usr/lib/sugarplum/payload/bin/sugarplum-windowserver";
                    sandbox.write(compositor, "a newer compositor");
                    let progress = r#"echo '{"version":1,"type":"result","code":"ok","text":""}' > "$here/root/run/sugarplum/setup/progress.jsonl""#;
                    sandbox.set(
                        "sudo",
                        &format!("echo active > \"$here/set/state\"\n{installs}\n{progress}\n{answer}\nexit 1"),
                    );
                    let person = Person::default();
                    let result = run_plain(&sandbox, command, &person);
                    if is_right {
                        assert_eq!(result, Ok(()), "{name}, {how}: {}", person.text());
                        person.heard("Title: Sugarplum is ");
                    } else {
                        is_another_version(result, &person, command);
                    }
                }
            }
        }
    }

    #[test]
    fn what_to_run_again_is_the_same_command() {
        let command = "`sugarplum update --from '/home/a build'`";
        let sandbox = installed_machine("from-again");
        sandbox.copy_package("/home/a build");
        sandbox.set("in-use", "exit 3");
        let (result, person) = update_from(&sandbox, "/home/a build");
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("Somebody is using Sugarplum right now.");
        person.heard(command);
        no_sudo(&sandbox);

        sandbox.set("in-use", "");
        sandbox.set("install", "echo 'install.sh: too bad' >&2; exit 4");
        let (result, person) = update_from(&sandbox, "/home/a build");
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard(command);
        person.heard("\nDetail: too bad");

        let archive = sandbox
            .machine
            .root
            .join("home/a build/darling/darling.tar.zst");
        File::create(archive).unwrap().set_len(4 << 40).unwrap();
        let (result, person) = update_from(&sandbox, "/home/a build");
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("There isn't enough space");
        person.heard(command);

        // Whoever only stops watching is not sent to a setup, which would install the package.
        let sandbox = installed_machine("from-watch");
        sandbox.copy_package("/home/build");
        sandbox.set("install", "while [[ ! -e $here/go ]]; do sleep 0.1; done");
        let mut person = Person::default();
        person.interrupts_at = Some("Checking that nobody is using Sugarplum");
        let result = update(person.front(&sandbox), Some(development("/home/build")));
        assert_eq!(result, Err(Unfinished::Interrupted));
        person.heard("The update goes on in the background. Run `sugarplum doctor`");
        person.did_not_hear("sugarplum setup");
        sandbox.write("go", "");
        while person.front(&sandbox).is_setup_running().unwrap() {
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn an_update_never_asks() {
        let sandbox = new_machine("update-first");
        let person = Person::new(&[]);
        assert_eq!(
            update(person.front(&sandbox), None),
            Err(Unfinished::Failed)
        );
        person.heard("isn't set up on this computer yet. | Run `sugarplum setup`");

        let sandbox = installed_machine("update-key");
        sandbox.write("root/etc/sugarplum/dsmos-key", "short");
        let person = Person::new(&[]);
        assert_eq!(
            update(person.front(&sandbox), None),
            Err(Unfinished::Failed)
        );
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
        update(person.front(&sandbox), None).unwrap();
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
        let _ = front.check_sudo("update --from '/a b'");
        person.heard(r"`su -c 'sugarplum update --from '\''/a b'\'''`.");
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

        // They don't send anybody to a setup, which installs the package if this one has just ended.
        let person = Person::default();
        let result = rollback(person.front(&sandbox), true);
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("Wait until it is done, then run `sugarplum rollback` again.");
        person.did_not_hear("sugarplum setup");
        let person = Person::default();
        let result = uninstall(person.front(&sandbox), true);
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("Wait until it is done, then run `sugarplum uninstall` again.");
        person.did_not_hear("sugarplum setup");
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Ok(()));
        person.heard("Wait until it is done, then run `sugarplum doctor` again.");
        person.did_not_hear("sugarplum setup");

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
            "versions/0123456789ab.new-abcdef/file",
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
