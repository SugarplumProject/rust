//! Every runtime path, and how the two sides of the Darling chroot name it.
//!
//! Shared files live under `/tmp/sugarplum` on the host, which Darling reaches
//! through [`DARLING_HOST_ROOT`]. Environment overrides are read through
//! [`sugarplum_env`].

#![forbid(unsafe_code)]

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use sugarplum_env as vars;

/// The host's root directory as seen from inside a Darling prefix.
pub const DARLING_HOST_ROOT: &str = "/Volumes/SystemRoot";

const RUNTIME_DIR: &str = "/tmp/sugarplum";
const LOGS: &str = "logs";

/// A path as Linux names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPath(PathBuf);

/// A path as a process inside a Darling prefix names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DarlingPath(PathBuf);

impl HostPath {
    /// A path on the host, as given: a test's temporary file, or an override.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// The same file as seen from inside a Darling prefix.
    #[must_use]
    fn to_darling(&self) -> DarlingPath {
        let mut rooted = PathBuf::from(DARLING_HOST_ROOT);
        rooted.push(self.0.strip_prefix("/").unwrap_or(&self.0));
        DarlingPath(rooted)
    }

    /// Give up the type and return the plain path.
    #[must_use]
    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }

    fn join(&self, name: &str) -> Self {
        Self(self.0.join(name))
    }
}

impl DarlingPath {
    /// A path as a process inside Darling names it, as given: an override, or a test's temporary file.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// Give up the type and return the plain path.
    #[must_use]
    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }
}

impl AsRef<Path> for HostPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for DarlingPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// The directory holding everything the two sides share.
#[must_use]
pub fn runtime_dir() -> HostPath {
    HostPath(PathBuf::from(RUNTIME_DIR))
}

fn in_logs(name: impl AsRef<Path>) -> HostPath {
    HostPath(runtime_dir().0.join(LOGS).join(name))
}

/// The WindowServer socket.
#[must_use]
pub fn socket() -> HostPath {
    HostPath(runtime_dir().0.join("windowserver.sock"))
}

/// The socket the Mach relay connects to: `SUGARPLUM_MACH_RELAY_SOCKET`, else [`socket`] as Darling names it.
#[must_use]
pub fn relay_socket() -> DarlingPath {
    vars::mach_relay::socket().map_or_else(|| socket().to_darling(), DarlingPath)
}

/// The Mach relay's log file: `SUGARPLUM_MACH_RELAY_LOG_FILE`, else `logs/mach-relay.log` in the runtime
/// directory as Darling names it.
#[must_use]
pub fn relay_log() -> DarlingPath {
    vars::mach_relay::log_file().map_or_else(|| in_logs("mach-relay.log").to_darling(), DarlingPath)
}

/// The socket the render server presents on: `SUGARPLUM_RENDER_SERVER_SOCKET`, else [`socket`] as Darling names it.
#[must_use]
pub fn render_server_socket() -> DarlingPath {
    vars::render_server::socket().map_or_else(|| socket().to_darling(), DarlingPath)
}

/// The render server's log file: `SUGARPLUM_RENDER_SERVER_LOG_FILE`, else `logs/render-server.log` in the runtime
/// directory as Darling names it.
#[must_use]
pub fn render_server_log() -> DarlingPath {
    vars::render_server::log_file()
        .map_or_else(|| in_logs("render-server.log").to_darling(), DarlingPath)
}

/// WindowServer's log file: `SUGARPLUM_WINDOWSERVER_LOG_FILE`, else `windowserver.log`
/// in `state_dir`, else in the runtime directory when there is no state directory.
#[must_use]
pub fn windowserver_log(state_dir: Option<&Path>) -> HostPath {
    const NAME: &str = "windowserver.log";
    vars::windowserver::log_file().map_or_else(
        || state_dir.map_or_else(|| in_logs(NAME), |dir| HostPath(dir.join(NAME))),
        HostPath,
    )
}

/// The folder of the setup service, for one run at a time. Only root can list it or write to it.
#[must_use]
pub fn setup_dir() -> HostPath {
    HostPath(PathBuf::from("/run/sugarplum/setup"))
}

/// What the setup service is asked to do.
#[must_use]
pub fn setup_request() -> HostPath {
    setup_dir().join("request.json")
}

/// The DSMOS key on its way to the setup service, which removes it when it ends.
#[must_use]
pub fn setup_key() -> HostPath {
    setup_dir().join("key")
}

/// How far the setup service is, for everybody to read (`docs/SETUP_PROGRESS.md`).
#[must_use]
pub fn setup_progress() -> HostPath {
    setup_dir().join("progress.jsonl")
}

/// Held by the program that starts the setup service, so that two don't do it at once.
#[must_use]
pub fn setup_lock() -> HostPath {
    setup_dir().join("lock")
}

/// Where Sugarplum is installed (`runtime/install.sh`).
#[must_use]
pub fn installed_dir() -> HostPath {
    HostPath(PathBuf::from("/opt/sugarplum"))
}

/// Where Apple's files are installed.
#[must_use]
pub fn installed_apple() -> HostPath {
    installed_dir().join("apple/20G1443")
}

/// The largest of Apple's files, in a folder with them.
#[must_use]
pub fn shared_cache(apple: &HostPath) -> HostPath {
    apple.join("dyld/dyld_shared_cache_x86_64")
}

/// The folder of the installed versions, each a payload in a folder that is called after its ID.
#[must_use]
pub fn installed_versions() -> HostPath {
    installed_dir().join("versions")
}

/// The installed version with an ID.
#[must_use]
pub fn installed_version(id: &str) -> HostPath {
    installed_versions().join(id)
}

/// Our installed files: a link to the version in use. It is a folder in an installation from before there were versions.
#[must_use]
pub fn installed_payload() -> HostPath {
    installed_dir().join("payload")
}

/// The same for the version before, if there is one.
#[must_use]
pub fn previous_payload() -> HostPath {
    installed_dir().join("payload.previous")
}

/// The link to the version that is in use again after a temporary one. It is only there while a temporary one is in use.
#[must_use]
pub fn chosen_payload() -> HostPath {
    installed_dir().join("chosen")
}

/// The script that installs a payload, in that payload.
#[must_use]
pub fn install_script(payload: &HostPath) -> HostPath {
    payload.join("runtime/install.sh")
}

/// The program that makes and checks system images, in a payload.
#[must_use]
pub fn image_builder(payload: &HostPath) -> HostPath {
    payload.join("runtime/image.py")
}

/// The compositor in a payload.
#[must_use]
pub fn payload_windowserver(payload: &HostPath) -> HostPath {
    payload.join("bin/sugarplum-windowserver")
}

/// All our programs in a payload, which make a session together.
#[must_use]
pub fn payload_programs(payload: &HostPath) -> [HostPath; 3] {
    [
        payload_windowserver(payload),
        payload.join("bin/sugarplum-mach-relay"),
        payload.join("bin/sugarplum-render-server"),
    ]
}

/// Darling in a payload, which is still packed.
#[must_use]
pub fn darling_archive(payload: &HostPath) -> HostPath {
    payload.join("darling/darling.tar.zst")
}

/// What says which system image belongs to an installed payload. That of the package has none.
#[must_use]
pub fn image_id(payload: &HostPath) -> HostPath {
    payload.join("image-id")
}

/// What says that an installed payload is a development version: a line with the folder that it came from. That of the package has none.
#[must_use]
pub fn development(payload: &HostPath) -> HostPath {
    payload.join("development")
}

/// What an installed version is called: a line with the name. Most have none, and neither has that of the package.
#[must_use]
pub fn version_name(payload: &HostPath) -> HostPath {
    payload.join("name")
}

/// What a system image says about itself, in that image.
#[must_use]
pub fn image_description(image: &HostPath) -> HostPath {
    image.join("image.json")
}

/// The folder of the system images.
#[must_use]
pub fn installed_images() -> HostPath {
    installed_dir().join("images")
}

/// The system image with an ID.
#[must_use]
pub fn installed_image(id: &str) -> HostPath {
    installed_images().join(id)
}

/// The link to the system image that is in use.
#[must_use]
pub fn current_image() -> HostPath {
    installed_dir().join("current")
}

/// The link to the system image of [`previous_payload`].
#[must_use]
pub fn previous_image() -> HostPath {
    installed_dir().join("previous")
}

/// The DSMOS key that the sessions use.
#[must_use]
pub fn installed_key() -> HostPath {
    HostPath(PathBuf::from("/etc/sugarplum/dsmos-key"))
}

/// An installed file that makes Sugarplum a choice on the login screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginFile {
    /// What it is a copy of, below the folder of a payload.
    pub name: &'static str,
    /// Where it is installed.
    pub place: HostPath,
}

/// All that make Sugarplum a choice on the login screen.
#[must_use]
pub fn login_files() -> [LoginFile; 3] {
    [
        (
            "runtime/session/sugarplum-session.sh",
            "/usr/local/bin/sugarplum-session",
        ),
        (
            "runtime/session/sddm/sugarplum.desktop",
            "/usr/local/share/wayland-sessions/sugarplum.desktop",
        ),
        (
            "runtime/session/sddm/sugarplum-sddm.conf",
            "/etc/sddm.conf.d/sugarplum.conf",
        ),
    ]
    .map(|(name, place)| LoginFile {
        name,
        place: HostPath::new(place),
    })
}

/// The user's Darling prefix, in their folder for data (`~/.local/share`). The session has `SUGARPLUM_RUNTIME_PREFIX` for another one.
#[must_use]
pub fn user_prefix(data_dir: &Path) -> HostPath {
    HostPath(data_dir.join("sugarplum/prefix"))
}

/// What says which Linux this is.
#[must_use]
pub fn os_release() -> HostPath {
    HostPath(PathBuf::from("/etc/os-release"))
}

/// A folder that is there if systemd runs the system.
#[must_use]
pub fn systemd_dir() -> HostPath {
    HostPath(PathBuf::from("/run/systemd/system"))
}

/// The link to the unit of the login screen that is turned on.
#[must_use]
pub fn display_manager() -> HostPath {
    HostPath(PathBuf::from("/etc/systemd/system/display-manager.service"))
}

/// Where the setup service has Apple's files unpacked. It is on the disk of [`installed_apple`], so that they can be renamed.
#[must_use]
pub fn setup_staging() -> HostPath {
    installed_dir().join("setup")
}

/// The folder in [`setup_staging`] that the user of the unpacking unit can write to.
#[must_use]
pub fn setup_unpack_dir() -> HostPath {
    setup_staging().join("files")
}

/// Apple's files as the setup service has them unpacked, until they get their place.
#[must_use]
pub fn unpacked_apple() -> HostPath {
    setup_unpack_dir().join("apple")
}

/// Our files as the package has them, which `install.sh` in there installs.
#[must_use]
pub fn package_payload() -> HostPath {
    HostPath(PathBuf::from("/usr/lib/sugarplum/payload"))
}

/// Create the runtime directory and its directory for logs under `root`, which is
/// [`runtime_dir`] as the caller sees it. They are world-writable and sticky,
/// because the compositor and the apps may run as different users.
///
/// # Errors
///
/// Returns an error if a directory is missing and cannot be created, or if this
/// process created it and cannot set its mode.
pub fn create_runtime_dirs(root: impl AsRef<Path>) -> io::Result<()> {
    let root = root.as_ref();
    for dir in [root, &root.join(LOGS)] {
        let created = match fs::create_dir(dir) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
            Err(error) => return Err(error),
        };
        // The umask masks the mode at creation, so set it afterwards. Another
        // user's existing directory cannot be changed, and need not be.
        match fs::set_permissions(dir, fs::Permissions::from_mode(0o1777)) {
            Err(error) if created => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn darling_paths() {
        assert_eq!(
            socket().to_darling().as_ref(),
            Path::new("/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock")
        );
    }

    #[test]
    fn relay_defaults_and_overrides() {
        vars::with_vars(&[], || {
            assert_eq!(relay_socket(), socket().to_darling());
            assert_eq!(
                relay_log().as_ref(),
                Path::new("/Volumes/SystemRoot/tmp/sugarplum/logs/mach-relay.log")
            );
        });
        let set = [
            (vars::mach_relay::SOCKET, "/x/s"),
            (vars::mach_relay::LOG_FILE, "/x/l"),
        ];
        vars::with_vars(&set, || {
            assert_eq!(relay_socket().as_ref(), Path::new("/x/s"));
            assert_eq!(relay_log().as_ref(), Path::new("/x/l"));
        });
    }

    #[test]
    fn render_server_defaults_and_overrides() {
        vars::with_vars(&[], || {
            assert_eq!(render_server_socket(), socket().to_darling());
            assert_eq!(
                render_server_log().as_ref(),
                Path::new("/Volumes/SystemRoot/tmp/sugarplum/logs/render-server.log")
            );
        });
        let set = [
            (vars::render_server::SOCKET, "/x/s"),
            (vars::render_server::LOG_FILE, "/x/l"),
        ];
        vars::with_vars(&set, || {
            assert_eq!(render_server_socket().as_ref(), Path::new("/x/s"));
            assert_eq!(render_server_log().as_ref(), Path::new("/x/l"));
        });
    }

    #[test]
    fn overrides_win_unless_empty() {
        let set = [
            (vars::render_server::SOCKET, "/x/y"),
            (vars::windowserver::LOG_FILE, "/x/y"),
        ];
        vars::with_vars(&set, || {
            assert_eq!(render_server_socket().as_ref(), Path::new("/x/y"));
            assert_eq!(windowserver_log(None).as_ref(), Path::new("/x/y"));
        });
        vars::with_vars(&[(vars::render_server::SOCKET, "")], || {
            assert_eq!(render_server_socket(), socket().to_darling());
        });
    }

    #[test]
    fn windowserver_log_uses_the_state_dir() {
        vars::with_vars(&[], || {
            assert_eq!(
                windowserver_log(Some(Path::new("/state/sugarplum"))).as_ref(),
                Path::new("/state/sugarplum/windowserver.log")
            );
            assert_eq!(
                windowserver_log(None).as_ref(),
                Path::new("/tmp/sugarplum/logs/windowserver.log")
            );
        });
    }

    #[test]
    fn runtime_dirs_are_shared_and_sticky() {
        let root = std::env::temp_dir().join(format!("sugarplum-paths-{}", std::process::id()));
        create_runtime_dirs(&root).unwrap();
        create_runtime_dirs(&root).unwrap();
        for dir in [root.clone(), root.join("logs")] {
            let mode = fs::metadata(dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, 0o1777);
        }
        fs::remove_dir_all(root).unwrap();
    }
}
