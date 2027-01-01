//! What `sudo` runs: it passes the request on to the service.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use sugarplum_installer_apple_media::KeyError;
use sugarplum_paths as paths;
use zeroize::Zeroizing;

use crate::machine::{Machine, remove};
use crate::progress::{Code, Event, Outcome, Step, Writer};
use crate::service::is_no_space;
use crate::source::Source;
use crate::versions::VersionName;

/// The unit of the setup, whose file is `systemd/sugarplum-setup.service`.
pub(crate) const SERVICE: &str = "sugarplum-setup.service";

/// The input is no longer than this: a request with the longest path, and the key.
pub(crate) const MAX_INPUT: usize = 64 << 10;

/// The version of the request. This program writes and reads it, so another one means that it was updated in between.
const VERSION: u32 = 3;

/// What the service has to do. The key is not in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    version: u32,
    /// The installer to unpack. Without one, Apple's files that are installed stay.
    installer: Option<PathBuf>,
    /// The folder with the development version to install. Without one, it is the version of the package.
    from: Option<PathBuf>,
    /// What that development version is called. The version of the package has no name.
    name: Option<VersionName>,
    /// Whether to read the system image in use, and to make it again if it is damaged.
    repair: bool,
}

/// Why the service was not started.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StartError {
    /// A setup runs already.
    #[error("a setup is running already")]
    Running,
    /// The input is not a request with a key. This does not say what it is, since it could be the key.
    #[error("the input is not a request for a setup")]
    Request,
    /// The key is not the right one.
    #[error("the key can't be used")]
    Key(#[from] KeyError),
    /// A file could not be written.
    #[error("could not write {}", path.display())]
    Write {
        /// Which one.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// A signal came before the service was started.
    #[error("it was stopped before the setup began")]
    Stopped,
    /// systemd did not start the service.
    #[error("systemd did not start {SERVICE}: {0}")]
    Systemd(String),
}

impl StartError {
    /// The same for a progress line.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        let code = match self {
            Self::Running => Code::Locked,
            Self::Key(_) => Code::Key,
            Self::Write { source, .. } if is_no_space(source) => Code::NoSpace,
            Self::Stopped => Code::Stopped,
            Self::Request | Self::Write { .. } | Self::Systemd(_) => Code::Failed,
        };
        let text = match self {
            Self::Key(error) => error.to_string(),
            Self::Write { source, .. } => format!("{self}: {source}"),
            Self::Running | Self::Request | Self::Stopped | Self::Systemd(_) => self.to_string(),
        };
        Outcome::failure(code, text)
    }
}

impl Request {
    /// Asks for an installation, with the files of an installer or with those that are there. The path has to be absolute.
    #[must_use]
    pub const fn new(installer: Option<PathBuf>) -> Self {
        Self {
            version: VERSION,
            installer,
            from: None,
            name: None,
            repair: false,
        }
    }

    /// The same, but it also repairs the system image in use.
    #[must_use]
    pub const fn with_repair(mut self) -> Self {
        self.repair = true;
        self
    }

    /// The same, but it installs the development version in a folder, under a name if there is one. The path has to be absolute.
    #[must_use]
    pub fn with_folder(mut self, folder: PathBuf, name: Option<VersionName>) -> Self {
        self.from = Some(folder);
        self.name = name;
        self
    }

    pub(crate) const fn repairs(&self) -> bool {
        self.repair
    }

    pub(crate) fn installer(&self) -> Option<&Path> {
        self.installer.as_deref()
    }

    pub(crate) fn source(&self) -> Source {
        self.from.as_deref().map_or(Source::Package, |folder| {
            Source::folder(folder, self.name.clone())
        })
    }

    /// Writes what [`start()`] reads: the request on a line, then the key if one has to be installed.
    ///
    /// # Errors
    ///
    /// If it can't be written, or if a path is not UTF-8.
    pub fn send(&self, key: Option<&[u8]>, mut output: impl Write) -> io::Result<()> {
        let mut line = serde_json::to_vec(self)?;
        line.push(b'\n');
        output.write_all(&line)?;
        output.write_all(key.unwrap_or_default())?;
        output.flush()
    }

    pub(crate) fn from_json(json: &[u8]) -> Option<Self> {
        let request: Self = serde_json::from_slice(json).ok()?;
        let absolute = [&request.installer, &request.from]
            .into_iter()
            .flatten()
            .all(|path| path.is_absolute());
        let is_named_well = request.name.is_none() || request.from.is_some();
        (request.version == VERSION && absolute && is_named_well).then_some(request)
    }

    /// What the service will do, in order.
    fn steps(&self) -> Vec<Step> {
        let unpack = [Step::Unpack, Step::Compare];
        let install = [
            Step::Check,
            Step::Apple,
            Step::Key,
            Step::Payload,
            Step::Image,
            Step::Switch,
            Step::Session,
            Step::Clean,
        ];
        let unpack = unpack.into_iter().filter(|_| self.installer.is_some());
        unpack.chain(install).collect()
    }
}

/// Starts the service with the request and the key that [`Request::send()`] wrote to `input`, and does not wait for its end.
///
/// The progress file is a new one when this returns.
///
/// The caller must not end on a signal but set `stop` then. So there are only two ways this can end: the service has the request and the
/// key, or they are removed.
///
/// # Errors
///
/// Nothing has changed then. The key is in no error.
pub fn start(machine: &Machine, input: impl Read, stop: &AtomicBool) -> Result<(), StartError> {
    // With its full size from the start, as growing would leave parts of the key in memory.
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_INPUT));
    input
        .take(MAX_INPUT as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| StartError::Request)?;
    let end = bytes
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or(StartError::Request)?;
    let (line, key) = (&bytes[..end], &bytes[end + 1..]);
    let request = Request::from_json(line).ok_or(StartError::Request)?;
    if !key.is_empty() {
        (machine.check_key)(key)?;
    }

    let _lock = lock(machine)?;
    let key_file = machine.at(&paths::setup_key());
    let request_file = machine.at(&paths::setup_request());
    let started = (|| {
        let write = |path: &Path, mode, contents: &[u8]| {
            create(path, mode)
                .and_then(|mut file| file.write_all(contents))
                .map_err(write_error(path))
        };
        write(&request_file, 0o600, line)?;
        // Before the service runs, so that nobody takes the end of the last one for that of this one.
        let progress = machine.at(&paths::setup_progress());
        let steps = request.steps();
        create(&progress, 0o644)
            .and_then(|file| Writer::new(file).write(Event::Start { steps }))
            .map_err(write_error(&progress))?;
        // The key last, so that it is there for the shortest time.
        remove(&key_file).map_err(write_error(&key_file))?;
        if !key.is_empty() {
            write(&key_file, 0o600, key)?;
        }
        if stop.load(Ordering::Relaxed) {
            return Err(StartError::Stopped);
        }
        start_service(machine)
    })();
    if started.is_err() {
        // It has an error already, and there may be nothing to remove.
        let _ = remove(&key_file);
        let _ = remove(&request_file);
    }
    started
}

/// Starts the service. If this fails, it does not run, and will not either.
fn start_service(machine: &Machine) -> Result<(), StartError> {
    let Err(error) = systemctl(machine, &["start", SERVICE]) else {
        return Ok(());
    };
    // systemctl only waits for systemd, which can have done it all the same, for example if somebody has ended systemctl.
    if matches!(is_running(machine), Ok(true)) {
        return Ok(());
    }
    // It can still be waiting for its turn.
    let _ = systemctl(machine, &["stop", SERVICE]);
    Err(error)
}

/// While there is one, nothing else can begin.
pub(crate) struct Lock(File);

impl Drop for Lock {
    /// Closing the file is not enough: a process that another thread is just starting has it too, for a moment.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Makes sure that no setup, rollback or removal runs, and that none begins until this is dropped.
pub(crate) fn lock(machine: &Machine) -> Result<Lock, StartError> {
    let folder = machine.at(&paths::setup_dir());
    for (folder, mode) in [(folder.parent(), 0o755), (Some(&*folder), 0o711)] {
        if let Some(folder) = folder {
            machine
                .make_folder(folder, mode)
                .map_err(write_error(folder))?;
        }
    }
    let path = machine.at(&paths::setup_lock());
    // Not one that others can open, because they could lock it too.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
        .map_err(write_error(&path))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(StartError::Running),
        Err(TryLockError::Error(error)) => return Err(write_error(&path)(error)),
    }
    let lock = Lock(lock);
    if is_running(machine)? {
        return Err(StartError::Running);
    }
    Ok(lock)
}

fn write_error(path: &Path) -> impl FnOnce(io::Error) -> StartError {
    let path = path.to_owned();
    |source| StartError::Write { path, source }
}

/// Makes a new file, also if there is one of that name.
fn create(path: &Path, mode: u32) -> io::Result<File> {
    remove(path)?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    // The umask can have taken some of it.
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    Ok(file)
}

/// Whether the service runs. Any user can ask that.
pub(crate) fn is_running(machine: &Machine) -> Result<bool, StartError> {
    let state = systemctl(
        machine,
        &["show", "--property=ActiveState", "--value", SERVICE],
    )?;
    Ok(!matches!(state.trim(), "inactive" | "failed"))
}

/// The output of `systemctl`.
pub(crate) fn systemctl(machine: &Machine, arguments: &[&str]) -> Result<String, StartError> {
    let output = machine
        .command("systemctl")
        .args(arguments)
        // Ctrl-C on the terminal is for this program, which has to know how systemctl ended.
        .process_group(0)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| StartError::Systemd(error.to_string()))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        Err(StartError::Systemd(error.trim().to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{GO_ON, KEY, Sandbox};

    fn input(request: &Request, key: Option<&[u8]>) -> Vec<u8> {
        let mut bytes = Vec::new();
        request.send(key, &mut bytes).unwrap();
        bytes
    }

    #[test]
    fn the_service_gets_the_request_and_the_key() {
        let sandbox = Sandbox::new("start");
        let request = Request::new(Some("/home/a b/Installer.iso".into()))
            .with_folder("/home/a b/payload".into(), "issue-1".parse().ok());
        start(&sandbox.machine, &*input(&request, Some(KEY)), &GO_ON).unwrap();
        let read = |path| fs::read(sandbox.machine.at(&path)).unwrap();
        assert_eq!(
            Request::from_json(&read(paths::setup_request())),
            Some(request)
        );
        assert_eq!(read(paths::setup_key()), KEY);
        let mode = |path| {
            let metadata = fs::metadata(sandbox.machine.at(&path)).unwrap();
            metadata.permissions().mode() & 0o7777
        };
        assert_eq!(mode(paths::setup_dir()), 0o711);
        assert_eq!(mode(paths::setup_lock()), 0o600);
        assert_eq!(mode(paths::setup_request()), 0o600);
        assert_eq!(mode(paths::setup_key()), 0o600);
        assert_eq!(mode(paths::setup_progress()), 0o644);
        assert_eq!(
            sandbox.calls(),
            [
                "systemctl show --property=ActiveState --value sugarplum-setup.service",
                "systemctl start sugarplum-setup.service",
            ]
        );
        sandbox.assert_no_key(&[&paths::setup_key()]);
    }

    #[test]
    fn an_old_key_is_not_used_again() {
        let sandbox = Sandbox::new("start-old-key");
        start(
            &sandbox.machine,
            &*input(&Request::new(None), Some(KEY)),
            &GO_ON,
        )
        .unwrap();
        start(&sandbox.machine, &*input(&Request::new(None), None), &GO_ON).unwrap();
        assert!(!sandbox.machine.at(&paths::setup_key()).exists());
    }

    #[test]
    fn only_one_runs() {
        let sandbox = Sandbox::new("start-twice");
        sandbox.set("state", "deactivating");
        let request = input(&Request::new(None), Some(KEY));
        let result = start(&sandbox.machine, &*request, &GO_ON);
        assert!(matches!(result, Err(StartError::Running)), "{result:?}");
        assert!(!sandbox.machine.at(&paths::setup_progress()).exists());

        sandbox.set("state", "failed");
        let lock = File::create(sandbox.machine.at(&paths::setup_lock())).unwrap();
        lock.lock().unwrap();
        let result = start(&sandbox.machine, &*request, &GO_ON);
        assert!(matches!(result, Err(StartError::Running)), "{result:?}");
        lock.unlock().unwrap();
        start(&sandbox.machine, &*request, &GO_ON).unwrap();
    }

    #[test]
    fn the_key_does_not_stay_if_the_service_does_not_start() {
        let sandbox = Sandbox::new("start-fails");
        sandbox.set("start", "exit 1");
        let result = start(
            &sandbox.machine,
            &*input(&Request::new(None), Some(KEY)),
            &GO_ON,
        );
        assert!(matches!(result, Err(StartError::Systemd(_))), "{result:?}");
        sandbox.assert_no_key(&[]);
    }

    #[test]
    fn a_signal_leaves_nothing_behind() {
        let sandbox = Sandbox::new("start-signal");
        let request = input(&Request::new(None), Some(KEY));
        let result = start(&sandbox.machine, &*request, &AtomicBool::new(true));
        assert!(matches!(result, Err(StartError::Stopped)), "{result:?}");
        assert_eq!(result.unwrap_err().outcome().code, Code::Stopped);
        sandbox.assert_no_key(&[]);
        assert!(!sandbox.machine.at(&paths::setup_request()).exists());
        let calls = sandbox.calls();
        assert!(
            !calls.iter().any(|call| call.contains("start ")),
            "{calls:?}"
        );
    }

    #[test]
    fn the_service_keeps_its_files_if_only_systemctl_was_ended() {
        let sandbox = Sandbox::new("start-systemctl");
        sandbox.set("start", "echo activating > \"$here/set/state\"; exit 143");
        start(
            &sandbox.machine,
            &*input(&Request::new(None), Some(KEY)),
            &GO_ON,
        )
        .unwrap();
        assert!(sandbox.machine.at(&paths::setup_key()).exists());
        assert!(sandbox.machine.at(&paths::setup_request()).exists());

        // It has not begun yet, and must not begin without them.
        let sandbox = Sandbox::new("start-queued");
        sandbox.set("start", "exit 143");
        start(
            &sandbox.machine,
            &*input(&Request::new(None), Some(KEY)),
            &GO_ON,
        )
        .unwrap_err();
        sandbox.assert_no_key(&[]);
        let calls = sandbox.calls();
        assert_eq!(
            calls.last().unwrap(),
            "systemctl stop sugarplum-setup.service"
        );
    }

    #[test]
    fn systemctl_does_not_get_the_signals_of_the_terminal() {
        let sandbox = Sandbox::new("start-group");
        // Whether there is a process group with its number.
        sandbox.set("start", "kill -0 -- -$$");
        start(&sandbox.machine, &*input(&Request::new(None), None), &GO_ON).unwrap();
    }

    #[test]
    fn bad_input_starts_nothing() {
        let sandbox = Sandbox::new("start-bad");
        let key = String::from_utf8(KEY.to_vec()).unwrap();
        let good = input(&Request::new(None), None);
        let good = str::from_utf8(&good).unwrap();
        assert!(Request::from_json(good.trim_end().as_bytes()).is_some());
        for input in [
            String::new(),
            // The parts in the wrong order.
            format!("{key}\n{good}"),
            format!("\"{key}\"\n"),
            format!("{{\"{key}\":1}}\n"),
            good.trim_end().to_owned(),
            good.replace("\"version\":3", "\"version\":2"),
            good.replace("\"installer\":null", "\"installer\":\"Installer.iso\""),
            good.replace("\"from\":null", "\"from\":\"payload\""),
            good.replace("\"from\":null", "\"from\":\"\""),
            good.replace("\"from\"", "\"source\""),
            // A name without a folder, and what is no name.
            good.replace("\"name\":null", "\"name\":\"issue-1\""),
            good.replace("\"name\":null", "\"name\":\"--root\"")
                .replace("\"from\":null", "\"from\":\"/a\""),
            format!("{good}{key}\n"),
            format!("{good}{}", key.to_uppercase()),
        ] {
            let error = start(&sandbox.machine, input.as_bytes(), &GO_ON).unwrap_err();
            let shown = format!("{error} {error:?}");
            assert!(
                matches!(error, StartError::Request | StartError::Key(_)),
                "{shown}"
            );
            assert!(!shown.contains(&key), "{shown}");
        }
        assert!(sandbox.calls().is_empty());
        assert!(!sandbox.machine.at(&paths::setup_dir()).exists());
    }

    #[test]
    fn a_path_that_is_not_text_is_an_error() {
        use std::os::unix::ffi::OsStringExt;

        let path = || PathBuf::from(std::ffi::OsString::from_vec(b"/a\xff".to_vec()));
        for request in [
            Request::new(Some(path())),
            Request::new(None).with_folder(path(), None),
        ] {
            let mut bytes = Vec::new();
            request.send(None, &mut bytes).unwrap_err();
            assert!(bytes.is_empty());
        }
    }

    #[test]
    fn a_folder_that_others_can_change_is_refused() {
        let sandbox = Sandbox::new("start-folder");
        let folder = sandbox.machine.at(&paths::setup_dir());
        fs::create_dir_all(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
        let result = start(
            &sandbox.machine,
            &*input(&Request::new(None), Some(KEY)),
            &GO_ON,
        );
        assert!(
            matches!(result, Err(StartError::Write { .. })),
            "{result:?}"
        );
        sandbox.assert_no_key(&[]);
    }
}
