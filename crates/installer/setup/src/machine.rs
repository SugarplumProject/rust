//! What the setup works on: the system, or a folder in a test.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use rustix::process::{Gid, Uid};
use sugarplum_installer_apple_media::{
    BIG_SUR, DsmosKey, Error, Installer, KeyError, MacOsVersion, Release, SoftwareUpdate,
};
use sugarplum_paths::HostPath;

/// Where everything is.
#[derive(Clone)]
pub struct Machine {
    /// The folder that all paths are in.
    pub(crate) root: PathBuf,
    /// Where the programs are that it runs.
    pub(crate) search_path: OsString,
    /// This program, for the unit that unpacks.
    pub(crate) program: PathBuf,
    /// The user and the group that installed files belong to.
    pub(crate) owner: Owner,
    pub(crate) release: &'static Release<'static>,
    /// The kind of processor, as Linux names it.
    pub(crate) architecture: String,
    /// Whether this program runs as root, and so needs no `sudo`.
    pub(crate) is_root: bool,
    /// The folders of the user, if there is one with a home.
    pub(crate) user: Option<User>,
    /// Says which macOS an installer has.
    pub(crate) version_of: fn(&Path) -> Result<MacOsVersion, Error>,
    pub(crate) check_key: fn(&[u8]) -> Result<(), KeyError>,
}

/// Whom files belong to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Owner {
    pub(crate) user: Uid,
    pub(crate) group: Gid,
}

/// The folders of who runs a command.
#[derive(Clone, Debug)]
pub struct User {
    /// The home, for paths that begin with `~`.
    pub home: PathBuf,
    /// The folder for data, which is `~/.local/share` unless `XDG_DATA_HOME` says otherwise.
    pub data_dir: PathBuf,
}

impl Machine {
    /// The system that this program runs on. `user` is who runs it, if that is known.
    ///
    /// # Errors
    ///
    /// If this program does not know where it is.
    pub fn this(user: Option<User>) -> io::Result<Self> {
        Ok(Self {
            root: PathBuf::from("/"),
            search_path: OsString::from("/usr/sbin:/usr/bin:/sbin:/bin"),
            program: std::env::current_exe()?,
            owner: Owner {
                user: Uid::ROOT,
                group: Gid::ROOT,
            },
            release: &BIG_SUR,
            architecture: rustix::system::uname()
                .machine()
                .to_string_lossy()
                .into_owned(),
            is_root: rustix::process::geteuid().is_root(),
            user,
            version_of: |path| Ok(Installer::open(path)?.version().clone()),
            check_key: |key| DsmosKey::new(key).map(drop),
        })
    }

    pub(crate) fn at(&self, path: &HostPath) -> PathBuf {
        let path = path.as_ref();
        self.root.join(path.strip_prefix("/").unwrap_or(path))
    }

    /// A program with an environment that does not depend on who started this one.
    pub(crate) fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", &self.search_path)
            .env("LC_ALL", "C.UTF-8");
        command
    }

    pub(crate) fn has_program(&self, program: &str) -> bool {
        std::env::split_paths(&self.search_path).any(|folder| folder.join(program).is_file())
    }

    /// Makes a folder if it is not there. Either way, nobody but root may be able to change what is in it.
    pub(crate) fn make_folder(&self, path: &Path, mode: u32) -> io::Result<()> {
        match DirBuilder::new().mode(mode).create(path) {
            // The umask can have taken some of it.
            Ok(()) => fs::set_permissions(path, fs::Permissions::from_mode(mode))?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_dir()
            || metadata.uid() != self.owner.user.as_raw()
            || metadata.mode() & 0o022 != 0
        {
            return Err(io::Error::other(
                "it is not a folder that only root can change",
            ));
        }
        Ok(())
    }
}

impl fmt::Debug for Machine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Machine")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// Removes a file, a link or a folder with all that is in it. It is no error if there is none.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    let result = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
