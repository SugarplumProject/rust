//! Whether Sugarplum can run on this computer, and has the space for it.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use sugarplum_paths::{self as paths, HostPath};

use crate::face::Problem;
use crate::machine::Machine;
use crate::source::Source;
use crate::start::systemctl;
use crate::versions;

/// What Apple's files take on a disk with blocks of 4 KB: the files that `extract` writes from Big Sur 11.7.11, measured.
const APPLE_BYTES: u64 = 3_299_033_088;

/// The same without the shared cache.
const APPLE_WITHOUT_CACHE_BYTES: u64 = 849_555_456;

/// What the folders of an image take, measured. Its files can be those of the image before, but not its folders.
const IMAGE_FOLDERS_BYTES: u64 = 82_000_000;

/// Darling takes this many times the space of its archive, which `install.sh` counts with too.
const UNPACKED: u64 = 6;

/// What Linux calls the processor that Sugarplum needs.
const ARCHITECTURE: &str = "x86_64";

/// The name of this Linux, if Sugarplum runs on it.
pub(crate) fn check(machine: &Machine) -> Result<String, Problem> {
    let release = fs::read_to_string(machine.at(&paths::os_release())).unwrap_or_default();
    let value = |name: &str| {
        release
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.trim_matches(['"', '\'']))
    };
    if (value("ID"), value("VERSION_ID")) != (Some("debian"), Some("13")) {
        let name = value("PRETTY_NAME").unwrap_or("another system");
        return Err(Problem::new(
            format!("Sugarplum needs Debian 13, and this computer has {name}."),
            "It can't be set up here yet. Nothing was changed.",
        ));
    }
    if machine.architecture != ARCHITECTURE {
        return Err(Problem::new(
            format!(
                "Sugarplum needs a 64-bit Intel or AMD processor, and this one is {}.",
                machine.architecture
            ),
            "It can't be set up on this computer yet. Nothing was changed.",
        ));
    }
    if !machine.at(&paths::systemd_dir()).is_dir() {
        return Err(Problem::new(
            "Sugarplum's setup needs systemd, and it isn't running here.",
            "Start Debian the normal way, not in a container or a rescue shell, and try again.",
        ));
    }
    Ok("Debian 13".to_owned())
}

/// What this computer shows for logging in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LoginScreen {
    /// The one that Sugarplum is tested with.
    Sddm,
    /// Another one, with its name. Sugarplum's entry is a usual one, so it may well show that.
    Other(String),
    /// None that systemd knows, such as on a server.
    Missing,
}

pub(crate) fn login_screen(machine: &Machine) -> LoginScreen {
    let unit = fs::read_link(machine.at(&paths::display_manager()));
    match unit.as_deref().ok().and_then(Path::file_stem) {
        None => LoginScreen::Missing,
        Some(name) if name == "sddm" => LoginScreen::Sddm,
        Some(name) => LoginScreen::Other(name.to_string_lossy().into_owned()),
    }
}

/// Whether the login screen runs. One that was just installed starts with the computer.
pub(crate) fn is_login_screen_running(machine: &Machine) -> bool {
    systemctl(machine, &["is-active", "display-manager.service"]).is_ok()
}

impl LoginScreen {
    /// What the user should know about it. `None` if there is nothing to say.
    pub(crate) fn warning(&self) -> Option<String> {
        match self {
            Self::Sddm => None,
            Self::Other(name) => Some(format!(
                "Your login screen is {name}. Sugarplum is only tested with SDDM so far, so it may not show up there, or not start."
            )),
            Self::Missing => Some(
                "This computer has no login screen, and Sugarplum is started from one. You can install one at any time: `sudo apt install sddm sddm-theme-debian-maui`."
                    .to_owned(),
            ),
        }
    }
}

/// How many bytes an installation from `source` takes until it is done, the unpacked files included. It is rather too much than too little.
///
/// `makes_image` says that the image has to be made again although our files are the same.
pub(crate) fn needed_space(
    machine: &Machine,
    source: &Source,
    has_installer: bool,
    makes_image: bool,
) -> io::Result<u64> {
    fn size_on_disk(path: &Path) -> io::Result<u64> {
        let metadata = fs::symlink_metadata(path)?;
        let mut size = metadata.blocks() * 512;
        if metadata.is_dir() {
            for entry in fs::read_dir(path)? {
                size += size_on_disk(&entry?.path())?;
            }
        }
        Ok(size)
    }

    let given = source.payload();
    let mut needed = size_on_disk(&machine.at(&given))? + IMAGE_FOLDERS_BYTES;
    if has_installer {
        needed += APPLE_BYTES;
        if machine.at(&paths::installed_apple()).exists() {
            // The old files stay until the new ones are complete.
            needed += APPLE_WITHOUT_CACHE_BYTES;
        }
    }
    let size = |payload: &HostPath| {
        let archive = machine.at(&paths::darling_archive(payload));
        fs::metadata(archive).map(|metadata| metadata.len())
    };
    let new = size(&given)?;
    // As much as install.sh asks for then, though it links what is still right.
    let has_image = !makes_image && machine.at(&paths::current_image()).exists();
    // What did not change takes no space in another image.
    if !has_image || size(&paths::installed_payload()).ok() != Some(new) {
        needed += new * UNPACKED;
    }
    if !has_image || has_installer {
        needed += APPLE_WITHOUT_CACHE_BYTES;
    }
    Ok(needed)
}

/// How many bytes are free where Sugarplum is installed, or will be.
pub(crate) fn free_space(machine: &Machine) -> io::Result<u64> {
    let folder = machine.at(&paths::installed_dir());
    let folder = folder
        .ancestors()
        .find(|folder| folder.is_dir())
        .unwrap_or(&machine.root);
    let disk = rustix::fs::statvfs(folder)?;
    Ok(disk.f_bavail * disk.f_frsize)
}

/// Whether a run that was cut short has left files that the next one removes. Not all of them can be measured without root.
///
/// They are what a setup has unpacked, what is beside its place, and images that no version has.
pub(crate) fn has_leftovers(machine: &Machine) -> bool {
    let names = |folder: &Path| -> Vec<OsString> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.file_name()).collect()
    };
    let is_beside = |name: &OsString| {
        name.as_encoded_bytes()
            .windows(5)
            .any(|part| part == b".new-")
    };
    let images = machine.at(&paths::installed_images());
    let mut used: Vec<OsString> = versions::installed(machine)
        .iter()
        .map(|version| version.image.to_string().into())
        .collect();
    // It stays even if the version with it is damaged.
    let current = fs::read_link(machine.at(&paths::current_image())).ok();
    used.extend(current.as_deref().and_then(Path::file_name).map(Into::into));
    machine.at(&paths::setup_staging()).exists()
        || names(&machine.at(&paths::installed_dir()))
            .iter()
            .any(is_beside)
        || names(&machine.at(&paths::installed_versions()))
            .iter()
            .any(is_beside)
        || machine
            .at(&paths::installed_apple())
            .parent()
            .is_some_and(|folder| names(folder).iter().any(is_beside))
        || names(&images).into_iter().any(|name| !used.contains(&name))
}

/// Whether there are versions that only stay while there is space for them. The part for root removes as many as it has to.
pub(crate) fn has_spare_versions(machine: &Machine) -> bool {
    versions::installed(machine)
        .iter()
        .any(versions::Version::is_spare)
}

/// As people read it. What is needed has to be rounded up.
pub(crate) fn gigabytes(bytes: u64) -> String {
    let tenths = bytes.div_ceil(100_000_000);
    format!("{}.{} GB", tenths / 10, tenths % 10)
}
