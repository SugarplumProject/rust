//! What the service does.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt, lchown};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use rustix::fs::OFlags;
use sugarplum_installer_apple_media::{Options, verify};
use sugarplum_paths as paths;
use zeroize::Zeroizing;

use crate::computer;
use crate::installer;
use crate::machine::{Machine, Owner, remove};
use crate::progress::{Code, Event, Outcome, Step, Writer};
use crate::source::Source;
use crate::start::{Request, systemctl};
use crate::unpack::{self, UNPACK_SERVICE};

/// The progress file, which any thread can write to.
pub(crate) struct Log(Mutex<Writer<File>>);

impl Log {
    /// The one that [`start()`](crate::start()) made. A new one could be missed by who reads that.
    fn open(machine: &Machine) -> io::Result<Self> {
        let path = machine.at(&paths::setup_progress());
        let file = OpenOptions::new().append(true).open(path)?;
        Ok(Self(Mutex::new(Writer::new(file))))
    }

    /// The setup goes on if this fails, because it is worth more than its progress.
    pub(crate) fn write(&self, event: Event) {
        let mut writer = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = writer.write(event) {
            eprintln!("sugarplum: could not write the progress: {error}");
        }
    }
}

/// Does what the request says that [`start()`](crate::start()) wrote. The progress file has the same outcome as its last line.
///
/// # Errors
///
/// Why it is not installed.
pub fn run(machine: &Machine) -> Result<(), Outcome> {
    let log = Log::open(machine).map_err(|error| {
        remove_files(machine);
        let text = format_args!("no setup was asked for, as there is no progress file: {error}");
        Outcome::failure(Code::Failed, text)
    })?;
    let result = install(machine, &log);
    // Before the result, so that nothing is left when somebody reads that.
    remove_files(machine);
    log.write(Event::Result(match &result {
        Ok(()) => Outcome::ok(),
        Err(outcome) => outcome.clone(),
    }));
    result
}

/// Puts everything in order if [`run()`] could not, since it was killed.
///
/// systemd runs it whenever the service ended.
pub fn clean_up(machine: &Machine) {
    // First of all, as the rest can fail or take a while.
    remove_or_say(&machine.at(&paths::setup_key()));
    if machine.at(&paths::setup_staging()).exists() {
        // It would go on writing there. If it does not run, this fails.
        let _ = systemctl(machine, &["stop", UNPACK_SERVICE]);
    }
    remove_files(machine);
    let progress = fs::read_to_string(machine.at(&paths::setup_progress())).unwrap_or_default();
    let last = progress.lines().last().map(Event::from_line);
    if !matches!(last, Some(Ok(Event::Result(_))))
        && let Ok(log) = Log::open(machine)
    {
        let text = "the setup was stopped before it was done. It can be started again";
        log.write(Event::Result(Outcome::failure(Code::Stopped, text)));
    }
}

/// Removes what a setup leaves, the key first.
fn remove_files(machine: &Machine) {
    remove_or_say(&machine.at(&paths::setup_key()));
    remove_or_say(&machine.at(&paths::setup_request()));
    remove_or_say(&machine.at(&paths::setup_staging()));
}

fn remove_or_say(path: &Path) {
    if let Err(error) = remove(path) {
        eprintln!("sugarplum: could not remove {}: {error}", path.display());
    }
}

/// An outcome for an error of the system.
pub(crate) fn failure(what: impl std::fmt::Display) -> impl FnOnce(io::Error) -> Outcome {
    move |error| {
        let code = if is_no_space(&error) {
            Code::NoSpace
        } else {
            Code::Failed
        };
        Outcome::failure(code, format_args!("{what}: {error}"))
    }
}

pub(crate) fn is_no_space(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

fn install(machine: &Machine, log: &Log) -> Result<(), Outcome> {
    /// Opens the file or the disk that the user named. It can be in a folder that only the user and root can enter.
    fn open_installer(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            // Opening a pipe would wait for its other end.
            .custom_flags(OFlags::NONBLOCK.bits().cast_signed())
            .open(path)?;
        let kind = file.metadata()?.file_type();
        if kind.is_file() || kind.is_block_device() {
            Ok(file)
        } else {
            Err(io::Error::other("it is neither a file nor a disk"))
        }
    }

    // Of a run that could not clean up, for example because of a power loss. It has gigabytes, which this one needs.
    remove(&machine.at(&paths::setup_staging()))
        .map_err(failure("could not remove an old folder of the setup"))?;
    let request = fs::read(machine.at(&paths::setup_request()))
        .map_err(failure("could not read the request"))?;
    let request = Request::from_json(&request)
        .ok_or_else(|| Outcome::failure(Code::Failed, "the request can't be understood"))?;
    let key = machine.at(&paths::setup_key());
    let has_key = match fs::read(&key).map(Zeroizing::new) {
        Ok(text) => {
            (machine.check_key)(&text).map_err(|error| Outcome::failure(Code::Key, error))?;
            true
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(failure("could not read the key")(error)),
    };
    let source = request.source();
    let apple = match request.installer() {
        Some(path) => {
            // Before the work of minutes. install.sh looks again when it begins.
            installer::refuse_session(machine, &source)?;
            let installer = open_installer(path).map_err(|error| {
                // The user's side has read it, so it is a place that only the user can enter, such as a mounted server.
                let code = if error.kind() == io::ErrorKind::PermissionDenied {
                    Code::InstallerUnreadable
                } else {
                    Code::Installer
                };
                // Without its path, because everybody can read this.
                Outcome::failure(code, format_args!("could not open the installer: {error}"))
            })?;
            installer::tidy(machine, &source)?;
            check_space(machine, &source)?;
            unpack_apple(machine, &source, installer, log)?
        }
        None => None,
    };
    installer::install(
        machine,
        &source,
        apple.as_deref(),
        has_key.then_some(key.as_path()),
        request.repairs(),
        log,
    )
}

/// Fails if there is too little space for a setup that unpacks an installer. The user's side has looked too, but it can't tell how much is
/// free after the leftovers of an earlier run are gone.
fn check_space(machine: &Machine, source: &Source) -> Result<(), Outcome> {
    let cannot = "could not find out how much space is free";
    let needed = computer::needed_space(machine, source, true, false).map_err(failure(cannot))?;
    let free = computer::free_space(machine).map_err(failure(cannot))?;
    if free < needed {
        let (needed, free) = (computer::gigabytes(needed), computer::gigabytes(free));
        let text = format_args!("it needs {needed} in /opt/sugarplum, and {free} are free");
        return Err(Outcome::failure(Code::NoSpace, text));
    }
    Ok(())
}

/// Unpacks Apple's files and makes sure that they are Apple's. If none are installed, they are then, else it returns where they are.
fn unpack_apple(
    machine: &Machine,
    source: &Source,
    installer: File,
    log: &Log,
) -> Result<Option<PathBuf>, Outcome> {
    let make = |path: &Path| {
        let error = failure(format!("could not make {}", path.display()));
        machine.make_folder(path, 0o755).map_err(error)
    };
    make(&machine.at(&paths::installed_dir()))?;

    log.write(Event::Step { step: Step::Unpack });
    unpack::run_unit(machine, installer, log)?;

    log.write(Event::Step {
        step: Step::Compare,
    });
    take_over(&machine.at(&paths::setup_staging()), machine.owner)
        .map_err(failure("could not take over the unpacked files"))?;
    let report = |progress: sugarplum_installer_apple_media::Progress| {
        log.write(Event::Progress {
            done: progress.done,
            total: progress.total,
        });
    };
    let options = Options {
        progress: Some(&report),
        ..Options::default()
    };
    let unpacked = machine.at(&paths::unpacked_apple());
    // What unpacked them read untrusted data, and could also have written the signatures. So nothing that it says counts.
    verify(machine.release, &unpacked, &options)
        .map_err(|error| Outcome::failure(Code::Installer, unpack::with_sources(&error)))?;

    let installed = machine.at(&paths::installed_apple());
    if fs::symlink_metadata(&installed).is_ok() {
        // Somebody can have logged in since, and has the old cache in use.
        installer::refuse_session(machine, source)?;
        // install.sh exchanges the two. But it would keep a damaged cache, as it only looks at its size and its UUID. So that one gets
        // its place now, which also saves copying it. If the folder is not as it should be, install.sh copies it.
        let [new, old] = [paths::unpacked_apple(), paths::installed_apple()]
            .map(|apple| machine.at(&paths::shared_cache(&apple)));
        if new.is_file()
            && let Some(folder) = old.parent()
            && machine.make_folder(folder, 0o755).is_ok()
        {
            rustix::fs::sync();
            fs::rename(new, old).map_err(failure("could not replace the shared cache"))?;
        }
        return Ok(Some(unpacked));
    }
    if let Some(parent) = installed.parent() {
        make(parent)?;
    }
    // After a power loss there must not be a folder with its new name and empty files.
    rustix::fs::sync();
    fs::rename(&unpacked, &installed)
        .map_err(failure("could not move Apple's files to their place"))?;
    Ok(None)
}

/// Gives everything in a folder to root, with the modes that installed files have. It follows no links.
///
/// The folder itself is first, and closed to others until its mode is set again.
fn take_over(path: &Path, owner: Owner) -> io::Result<()> {
    lchown(path, Some(owner.user.as_raw()), Some(owner.group.as_raw()))?;
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_symlink() {
        return Ok(());
    }
    if !metadata.is_dir() && !metadata.is_file() {
        return Err(io::Error::other(format!(
            "{} is neither a file nor a folder",
            path.display()
        )));
    }
    if metadata.is_dir() {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        for entry in fs::read_dir(path)? {
            take_over(&entry?.path(), owner)?;
        }
    }
    let can_run = metadata.is_dir() || metadata.permissions().mode() & 0o100 != 0;
    let mode = if can_run { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::start;
    use crate::testing::{GO_ON, KEY, Sandbox, UNPACK};

    /// Starts the service as `sudo` does, and then is the service.
    fn set_up(sandbox: &Sandbox, installer: bool, key: Option<&[u8]>) -> Result<(), Outcome> {
        let path = sandbox.machine.root.join("Installer.iso");
        fs::write(&path, "an installer").unwrap();
        let mut input = Vec::new();
        Request::new(installer.then_some(path))
            .send(key, &mut input)
            .unwrap();
        start(&sandbox.machine, &*input, &GO_ON).unwrap();
        run(&sandbox.machine)
    }

    fn events(sandbox: &Sandbox) -> Vec<Event> {
        let progress = sandbox.read(&paths::setup_progress());
        progress
            .lines()
            .map(|line| Event::from_line(line).unwrap())
            .collect()
    }

    /// The outcome in the progress file, after it was made sure that nothing else is left.
    fn outcome(sandbox: &Sandbox) -> Outcome {
        for path in [
            paths::setup_key(),
            paths::setup_request(),
            paths::setup_staging(),
        ] {
            assert!(!sandbox.machine.at(&path).exists(), "{path:?}");
        }
        sandbox.assert_no_key(&[]);
        match events(sandbox).pop() {
            Some(Event::Result(outcome)) => outcome,
            last => panic!("{last:?}"),
        }
    }

    #[test]
    fn a_first_setup_installs_everything() {
        let sandbox = Sandbox::new("run");
        sandbox.set("unpack", UNPACK);
        set_up(&sandbox, true, Some(KEY)).unwrap();
        assert_eq!(outcome(&sandbox), Outcome::ok());

        let step = |step| Event::Step { step };
        let steps: Vec<_> = events(&sandbox)
            .into_iter()
            .filter(|event| matches!(event, Event::Step { .. }))
            .collect();
        // Not what the unit said, which is no part of its work.
        let expected = [Step::Unpack, Step::Compare, Step::Check, Step::Clean];
        assert_eq!(steps, expected.map(step));

        let tool = sandbox
            .machine
            .at(&paths::installed_apple())
            .join("tools/tool");
        assert_eq!(fs::read(&tool).unwrap(), b"a tool");
        let mode = fs::metadata(tool).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o644);

        let calls = sandbox.calls();
        // Apple's files are in their place already.
        let install = "install.sh install --payload /usr/lib/sugarplum/payload --key /run/sugarplum/setup/key --progress";
        assert_eq!(calls.last().unwrap(), install);
        let unit = calls
            .iter()
            .find(|call| call.starts_with("systemd-run"))
            .unwrap();
        assert!(unit.contains(" --property=ProtectHome=yes "), "{unit}");
        // Nobody but root and the unit's user can enter the folder that its own one is in, whatever that user does.
        let folders: Vec<_> = calls
            .iter()
            .filter_map(|call| call.strip_prefix("install -d "))
            .collect();
        let owner = sandbox.machine.owner.user;
        let outer = format!("-m 0710 -o {owner} -g sugarplum-setup /opt/sugarplum/setup");
        let own = "-m 0700 -o sugarplum-setup -g sugarplum-setup /opt/sugarplum/setup/files";
        assert_eq!(folders, [&*outer, own]);
        let writable = " --property=ReadWritePaths=/opt/sugarplum/setup/files ";
        assert!(unit.contains(writable), "{unit}");
        let end = " -- /bin/sugarplum internal unpack /opt/sugarplum/setup/files/apple";
        assert!(unit.ends_with(end), "{unit}");
        // The second takes something out of the first.
        let filter = " --property=SystemCallFilter=@system-service --property=SystemCallFilter=~@network-io io_uring_setup io_uring_enter io_uring_register ";
        assert!(unit.contains(filter), "{unit}");
        // It gets the installer open, and not its name.
        assert!(!unit.contains("Installer.iso"), "{unit}");
    }

    #[test]
    fn the_unit_gets_the_installer_itself() {
        let sandbox = Sandbox::new("run-stdin");
        let read = "cat > \"$here/root/copy\"\n";
        sandbox.set("unpack", &format!("{read}{UNPACK}"));
        set_up(&sandbox, true, None).unwrap();
        let copy = fs::read(sandbox.machine.root.join("copy")).unwrap();
        assert_eq!(copy, b"an installer");
    }

    #[test]
    fn an_update_leaves_apples_files_and_the_key() {
        let sandbox = Sandbox::new("run-update");
        set_up(&sandbox, false, None).unwrap();
        assert_eq!(outcome(&sandbox), Outcome::ok());
        let install = "install.sh install --payload /usr/lib/sugarplum/payload --progress";
        assert_eq!(sandbox.calls()[2..], [install]);
    }

    #[test]
    fn a_development_version_is_installed_by_its_own_script() {
        let sandbox = Sandbox::new("run-from");
        sandbox.set("unpack", UNPACK);
        let folder = sandbox.copy_package("/home/a build");
        let installer = sandbox.machine.root.join("Installer.iso");
        fs::write(&installer, "an installer").unwrap();
        // Nothing of the package is used.
        fs::remove_dir_all(sandbox.machine.at(&paths::package_payload())).unwrap();
        for (installer, before) in [(None, &[][..]), (Some(installer), &["in-use", "tidy"])] {
            let mut input = Vec::new();
            Request::new(installer)
                .with_folder(folder.clone(), "issue-1".parse().ok())
                .send(None, &mut input)
                .unwrap();
            start(&sandbox.machine, &*input, &GO_ON).unwrap();
            run(&sandbox.machine).unwrap();
            let calls = sandbox.calls();
            let scripts: Vec<_> = calls
                .iter()
                .filter_map(|call| call.strip_prefix("install.sh "))
                .collect();
            let mut expected: Vec<_> = before
                .iter()
                .map(|command| format!("{command} --progress"))
                .collect();
            expected.push(
                "install --payload /home/a build --development --name issue-1 --progress"
                    .to_owned(),
            );
            assert_eq!(scripts, expected);
            sandbox.forget_calls();
        }
    }

    #[test]
    fn files_that_are_installed_are_exchanged_by_the_script() {
        let sandbox = Sandbox::new("run-exchange");
        sandbox.set("unpack", UNPACK);
        let installed = sandbox.machine.at(&paths::installed_apple());
        fs::create_dir_all(&installed).unwrap();
        set_up(&sandbox, true, None).unwrap();
        assert_eq!(outcome(&sandbox), Outcome::ok());
        let call = sandbox.calls().pop().unwrap();
        assert!(
            call.ends_with(" --apple /opt/sugarplum/setup/files/apple --progress"),
            "{call}"
        );
        // But for the cache, of which install.sh would keep a damaged one.
        assert_eq!(fs::read_dir(&installed).unwrap().count(), 1);
        assert_eq!(
            sandbox.read(&paths::shared_cache(&paths::installed_apple())),
            "a cache"
        );
    }

    #[test]
    fn nothing_that_the_unit_says_or_makes_is_trusted() {
        let ok = r#"echo '{"version":1,"type":"result","code":"ok","text":""}'"#;
        for (name, script, code) in [
            (
                "another-tool",
                UNPACK.replace("'a tool'", "'A tool'"),
                Code::Installer,
            ),
            ("nothing", ok.to_owned(), Code::Installer),
            (
                "a-link",
                UNPACK.replace("chmod 0600", "rm \"$out/tools/tool\"; ln -s /etc/passwd"),
                Code::Installer,
            ),
            (
                "a-pipe",
                UNPACK.replace("chmod 0600", "rm \"$out/tools/tool\"; mkfifo"),
                Code::Failed,
            ),
            (
                "more",
                format!("{UNPACK}touch \"$out/more\"\n"),
                Code::Installer,
            ),
            ("no-answer", String::new(), Code::Failed),
            ("ok-but-failed", format!("{UNPACK}exit 1\n"), Code::Failed),
            (
                "noise",
                "head -c 200000 /dev/zero\n".to_owned(),
                Code::Failed,
            ),
            ("another-code", ok.replace("ok", "session"), Code::Failed),
            (
                "damaged",
                ok.replace("ok", "installer")
                    .replace(r#""""#, r#""it is cut off""#)
                    + "; exit 1",
                Code::Installer,
            ),
            (
                "full",
                ok.replace("ok", "no-space") + "; exit 1",
                Code::NoSpace,
            ),
        ] {
            let sandbox = Sandbox::new(&format!("run-{name}"));
            sandbox.set("unpack", &script);
            let error = set_up(&sandbox, true, Some(KEY)).unwrap_err();
            assert_eq!(error.code, code, "{name}: {error:?}");
            assert_eq!(outcome(&sandbox), error, "{name}");
            let calls = sandbox.calls();
            assert!(
                !calls
                    .iter()
                    .any(|call| call.starts_with("install.sh install")),
                "{name}"
            );
            assert!(
                !sandbox.machine.at(&paths::installed_apple()).exists(),
                "{name}"
            );
        }
    }

    #[test]
    fn the_reason_of_the_script_is_the_outcome() {
        for (exit, code) in [
            (1, Code::Failed),
            (2, Code::Arguments),
            (3, Code::Session),
            (4, Code::Darling),
            (5, Code::Locked),
            (6, Code::NoPrevious),
            (7, Code::NoSpace),
            (8, Code::Key),
            (9, Code::PreviousDamaged),
            (130, Code::Stopped),
            (143, Code::Stopped),
        ] {
            let sandbox = Sandbox::new(&format!("run-exit-{exit}"));
            let script = format!("echo a warning >&2; echo 'install.sh: too bad' >&2; exit {exit}");
            sandbox.set("install", &script);
            let error = set_up(&sandbox, false, Some(KEY)).unwrap_err();
            assert_eq!(error, Outcome::failure(code, "too bad"));
            assert_eq!(outcome(&sandbox), error);
        }
    }

    #[test]
    fn a_key_that_is_not_the_key_installs_nothing() {
        let sandbox = Sandbox::new("run-key");
        let mut input = Vec::new();
        Request::new(None).send(Some(KEY), &mut input).unwrap();
        start(&sandbox.machine, &*input, &GO_ON).unwrap();
        fs::write(sandbox.machine.at(&paths::setup_key()), &KEY[1..]).unwrap();
        assert_eq!(run(&sandbox.machine).unwrap_err().code, Code::Key);
        assert_eq!(outcome(&sandbox).code, Code::Key);
        assert_eq!(sandbox.calls().len(), 2);
    }

    #[test]
    fn what_is_no_installer_is_not_opened() {
        for (name, path) in [
            ("folder", "opt"),
            ("missing", "nowhere"),
            ("device", "null"),
        ] {
            let sandbox = Sandbox::new(&format!("run-{name}"));
            let path = if name == "device" {
                PathBuf::from("/dev/null")
            } else {
                sandbox.machine.root.join(path)
            };
            let mut input = Vec::new();
            Request::new(Some(path))
                .send(Some(KEY), &mut input)
                .unwrap();
            start(&sandbox.machine, &*input, &GO_ON).unwrap();
            assert_eq!(run(&sandbox.machine).unwrap_err().code, Code::Installer);
            assert_eq!(outcome(&sandbox).code, Code::Installer);
            let progress = sandbox.read(&paths::setup_progress());
            assert!(!progress.contains("root"), "{progress}");
        }
    }

    #[test]
    fn an_installer_that_only_the_user_can_read_is_not_damaged() {
        if rustix::process::geteuid().is_root() {
            // Root can read everything here.
            return;
        }
        let sandbox = Sandbox::new("run-unreadable");
        let path = sandbox.machine.root.join("mounted/Installer.iso");
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(&path, "an installer").unwrap();
        let mode = |mode| {
            fs::set_permissions(path.parent().unwrap(), fs::Permissions::from_mode(mode)).unwrap();
        };
        let mut input = Vec::new();
        Request::new(Some(path.clone()))
            .send(None, &mut input)
            .unwrap();
        start(&sandbox.machine, &*input, &GO_ON).unwrap();
        mode(0);
        let result = run(&sandbox.machine);
        mode(0o755);
        assert_eq!(result.unwrap_err().code, Code::InstallerUnreadable);
        assert!(!sandbox.read(&paths::setup_progress()).contains("mounted"));
    }

    #[test]
    fn a_session_stops_it_before_the_work_begins() {
        let session = "printf 'session\\t77\\tcarol\\n'; exit 3";
        let sandbox = Sandbox::new("run-session");
        sandbox.set("unpack", UNPACK);
        sandbox.set("in-use", session);
        let error = set_up(&sandbox, true, None).unwrap_err();
        let text = "carol has a Sugarplum session (pid 77). Nothing was changed";
        assert_eq!(error, Outcome::failure(Code::Session, text));
        assert_eq!(outcome(&sandbox), error);
        assert_eq!(sandbox.calls()[2..], ["install.sh in-use --progress"]);

        // One that began while it unpacked: the cache that it uses stays.
        let sandbox = Sandbox::new("run-late-session");
        sandbox.set("unpack", &format!("touch \"$here/late\"\n{UNPACK}"));
        sandbox.set(
            "in-use",
            &format!("if [[ -e $here/late ]]; then {session}; fi"),
        );
        let cache = "root/opt/sugarplum/apple/20G1443/dyld/dyld_shared_cache_x86_64";
        sandbox.write(cache, "in use");
        let error = set_up(&sandbox, true, None).unwrap_err();
        assert_eq!(error.code, Code::Session);
        let cache = sandbox
            .machine
            .at(&paths::shared_cache(&paths::installed_apple()));
        assert_eq!(fs::read(cache).unwrap(), b"in use");

        // Whether a Darling matters is for install.sh to say.
        let sandbox = Sandbox::new("run-darling");
        sandbox.set("unpack", UNPACK);
        sandbox.set("in-use", "printf 'darling\\t77\\tcarol\\t\\n'; exit 4");
        set_up(&sandbox, true, None).unwrap();
    }

    #[test]
    fn leftovers_make_room_before_the_space_is_looked_at() {
        // Also without an installer.
        for installer in [true, false] {
            let sandbox = Sandbox::new(&format!("run-room-{installer}"));
            sandbox.set("unpack", UNPACK);
            let gone = "if [[ -e $here/root/opt/sugarplum/setup/apple.partial ]]; then exit 7; fi";
            sandbox.set("tidy", gone);
            sandbox.set("install", gone);
            let staging = sandbox.machine.at(&paths::setup_staging());
            fs::create_dir_all(staging.join("apple.partial")).unwrap();
            set_up(&sandbox, installer, None).unwrap();
        }

        let sandbox = Sandbox::new("run-no-room");
        sandbox.set("unpack", UNPACK);
        // It has no contents, and says that it has.
        let archive = sandbox.machine.at(&paths::package_payload());
        let archive = File::create(archive.join("darling/darling.tar.zst")).unwrap();
        archive.set_len(4 << 40).unwrap();
        let error = set_up(&sandbox, true, None).unwrap_err();
        assert_eq!(error.code, Code::NoSpace);
        let expected = ["install.sh in-use --progress", "install.sh tidy --progress"];
        assert_eq!(sandbox.calls()[2..], expected);
    }

    #[test]
    fn a_killed_setup_is_cleaned_up() {
        let sandbox = Sandbox::new("killed");
        let mut input = Vec::new();
        Request::new(None).send(Some(KEY), &mut input).unwrap();
        start(&sandbox.machine, &*input, &GO_ON).unwrap();
        let staging = sandbox.machine.at(&paths::setup_staging());
        fs::create_dir_all(staging.join("apple.partial/dyld")).unwrap();
        clean_up(&sandbox.machine);
        assert_eq!(outcome(&sandbox).code, Code::Stopped);
        let calls = sandbox.calls();
        assert_eq!(
            calls[2..],
            ["systemctl stop sugarplum-setup-unpack.service"]
        );
        // It also runs after a setup that ended by itself, and then changes nothing.
        let before = sandbox.read(&paths::setup_progress());
        clean_up(&sandbox.machine);
        assert_eq!(sandbox.read(&paths::setup_progress()), before);
    }

    #[test]
    fn leftovers_do_not_matter() {
        let sandbox = Sandbox::new("run-leftovers");
        sandbox.set("unpack", UNPACK);
        let staging = sandbox.machine.at(&paths::setup_staging());
        fs::create_dir_all(staging.join("apple.partial")).unwrap();
        fs::write(
            sandbox.machine.at(&paths::installed_dir()).join("other"),
            "?",
        )
        .unwrap();
        set_up(&sandbox, true, None).unwrap();
        assert_eq!(outcome(&sandbox), Outcome::ok());
        assert!(
            sandbox
                .machine
                .at(&paths::installed_dir())
                .join("other")
                .exists()
        );
    }

    #[test]
    fn the_key_is_in_no_output() {
        // This program again, because what a test prints can't be read in it.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .args(
                [
                    "a_first_setup_installs_everything",
                    "the_reason_of_the_script_is_the_outcome",
                    "a_key_that_is_not_the_key_installs_nothing",
                    "a_killed_setup_is_cleaned_up",
                ]
                .map(|test| format!("service::tests::{test}")),
            )
            .output()
            .unwrap();
        let output = [output.stdout, output.stderr].concat();
        let text = String::from_utf8_lossy(&output);
        assert!(
            text.contains("4 passed") && text.contains("installed something"),
            "{text}"
        );
        assert!(!text.contains(str::from_utf8(KEY).unwrap()), "{text}");
    }

    #[test]
    fn the_children_get_no_other_environment() {
        let sandbox = Sandbox::new("run-environment");
        sandbox.set("unpack", UNPACK);
        set_up(&sandbox, true, Some(KEY)).unwrap();
        let environments = sandbox.environments();
        for name in environments.lines().filter_map(|line| line.split_once('=')) {
            // The last three are Bash's own, and the one before macOS's.
            let known = [
                "PATH",
                "LC_ALL",
                "__CF_USER_TEXT_ENCODING",
                "PWD",
                "SHLVL",
                "_",
            ];
            assert!(known.contains(&name.0), "{}", name.0);
        }
    }

    #[test]
    fn the_unit_files_name_what_the_code_names() {
        let service = include_str!("../systemd/sugarplum-setup.service");
        assert!(service.contains("\nExecStart=/usr/bin/sugarplum internal run\n"));
        assert!(service.contains("\nExecStopPost=/usr/bin/sugarplum internal clean-up\n"));
        let user = include_str!("../systemd/sugarplum-setup.sysusers.conf");
        let entry = format!("\nu {} - ", unpack::USER);
        assert!(user.contains(&entry));
    }
}
