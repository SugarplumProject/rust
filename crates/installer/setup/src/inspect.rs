//! What is installed, and whether it is as it should be. This changes nothing, and needs no root.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

use derive_more::Display;
use sugarplum_installer_apple_media::{Difference, Error, Options, Progress, Property, verify};
use sugarplum_paths::{self as paths, HostPath, LoginFile};
use zeroize::Zeroizing;

use crate::face::{Face, Unfinished};
use crate::installer::for_each_line;
use crate::machine::Machine;

/// So many things that are wrong are named.
const NAMED: usize = 5;

/// Which system image it is: a hash of what it is made of, by `image.py`.
#[derive(Clone, Debug, Display, PartialEq, Eq)]
struct ImageId(String);

impl ImageId {
    /// The one in a text that has nothing else but white space.
    fn new(text: &str) -> Self {
        Self(text.trim().to_owned())
    }
}

/// How a part of the installation is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Finding {
    Right,
    Missing,
    /// It is there, but not as it should be.
    Wrong(String),
    /// Something keeps this from saying.
    Unknown(String),
}

impl Finding {
    pub(crate) const fn is_right(&self) -> bool {
        matches!(self, Self::Right)
    }

    /// For what is wrong and what can't be told, why.
    pub(crate) fn why(&self) -> &str {
        match self {
            Self::Right | Self::Missing => "",
            Self::Wrong(why) | Self::Unknown(why) => why,
        }
    }

    /// For a file that everybody has to be able to read, since a session does that as its user.
    fn of_error(path: &Path, error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            _ => Self::Wrong(format!("{}: {error}", path.display())),
        }
    }
}

/// Whether Sugarplum is installed, or a part of it. What a setup that was cut short has left does not count.
pub(crate) fn is_installed(machine: &Machine) -> bool {
    [
        paths::installed_payload(),
        paths::installed_apple(),
        paths::current_image(),
    ]
    .iter()
    .any(|path| fs::symlink_metadata(machine.at(path)).is_ok())
}

/// Apple's files, which it reads in full. What is there besides them does no harm.
pub(crate) fn apple(
    machine: &Machine,
    face: &dyn Face,
    interrupted: &AtomicBool,
) -> Result<Finding, Unfinished> {
    let folder = machine.at(&paths::installed_apple());
    if fs::symlink_metadata(&folder).is_err() {
        return Ok(Finding::Missing);
    }
    let report = |progress: Progress| face.progress(progress.done, progress.total);
    let options = Options {
        progress: Some(&report),
        cancel: Some(interrupted),
        ..Options::default()
    };
    Ok(match verify(machine.release, &folder, &options) {
        Ok(_) => Finding::Right,
        Err(Error::Cancelled) => return Err(Unfinished::Interrupted),
        Err(Error::Mismatch(wrong)) => {
            differences(wrong.into_iter().filter_map(|wrong| {
                let found = match wrong.difference {
                    Difference::Extra => return None,
                    Difference::Missing(_) => "missing",
                    Difference::OtherKind(_) => "something else",
                    Difference::OtherSignature => "another",
                    Difference::Changed { found, .. } => match found {
                        // A hash says nothing to people.
                        Property::Hash(_) | Property::Signature(_) => "not as Apple made it",
                        found => &found.to_string(),
                    },
                };
                Some(format!("{} is {found}", wrong.path))
            }))
        }
        Err(Error::ReadBack { path, source }) => match Finding::of_error(&path, &source) {
            // It was there a moment ago.
            Finding::Missing => Finding::Wrong(format!("{} is missing", path.display())),
            finding => finding,
        },
        Err(error) => Finding::Wrong(error.to_string()),
    })
}

/// The key that is stored. A session reads it as its user, so it is no use if only root can.
pub(crate) fn key(machine: &Machine) -> Finding {
    let path = machine.at(&paths::installed_key());
    // Its size does not matter, but nothing else is that short.
    let mut key = Zeroizing::new(Vec::with_capacity(128));
    if let Err(error) = File::open(&path).and_then(|file| file.take(128).read_to_end(&mut key)) {
        return Finding::of_error(&path, &error);
    }
    match (machine.check_key)(key.strip_suffix(b"\n").unwrap_or(&key)) {
        Ok(()) => Finding::Right,
        Err(error) => Finding::Wrong(error.to_string()),
    }
}

/// Our files, which are right if they are those of the package.
pub(crate) fn files(machine: &Machine) -> Finding {
    let package = machine.at(&paths::package_payload());
    let installed = machine.at(&paths::installed_payload());
    if fs::symlink_metadata(&installed).is_err() {
        return Finding::Missing;
    }
    let mut wrong = Vec::new();
    match compare(machine, &package, &installed, "", &mut wrong) {
        Ok(()) => differences(wrong.into_iter()),
        Err(error) => Finding::Wrong(error.to_string()),
    }
}

/// The system image in use, which is right if it is the one that the package and Apple's files give. Its contents are not read.
pub(crate) fn image(machine: &Machine) -> Finding {
    let link = machine.at(&paths::current_image());
    let current = match image_in_use(machine) {
        Ok(Some(id)) => id,
        Ok(None) => return Finding::Wrong("the system image is not one of Sugarplum's".to_owned()),
        Err(error) => return Finding::of_error(&link, &error),
    };
    let payload = machine.at(&paths::package_payload());
    let output = machine
        .command("python3")
        .arg("-I")
        .arg(machine.at(&paths::image_builder(&paths::package_payload())))
        .arg("id")
        .arg("--payload")
        .arg(&payload)
        .arg("--apple")
        .arg(machine.at(&paths::installed_apple()))
        .stdin(Stdio::null())
        .output();
    let wanted = match output {
        Ok(output) if output.status.success() => {
            ImageId::new(&String::from_utf8_lossy(&output.stdout))
        }
        Ok(output) => {
            return Finding::Unknown(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        Err(error) => return Finding::Unknown(format!("could not run python3: {error}")),
    };
    if current == wanted {
        Finding::Right
    } else {
        Finding::Wrong(format!(
            "the system image is {current}, and the package gives {wanted}"
        ))
    }
}

/// Whether a session can start. That needs the installed files and the image in use to be of the same version, and the image to be open to
/// everybody: `install.sh` closes it for a moment, and a power loss can keep it so.
pub(crate) fn is_complete(machine: &Machine) -> Finding {
    let link = machine.at(&paths::current_image());
    let file = machine.at(&paths::image_id(&paths::installed_payload()));
    match fs::metadata(&link) {
        // Root would not notice.
        Ok(metadata) if metadata.mode() & 0o555 != 0o555 => {
            return Finding::Wrong(format!("{} is closed to users", link.display()));
        }
        Ok(_) => {}
        Err(error) => return Finding::of_error(&link, &error),
    }
    match (image_in_use(machine), fs::read_to_string(&file)) {
        (Ok(Some(image)), Ok(id)) if ImageId::new(&id) == image => Finding::Right,
        (Err(error), _) => Finding::of_error(&link, &error),
        (_, Err(error)) => Finding::of_error(&file, &error),
        _ => Finding::Wrong("the system image is not the one of the installed files".to_owned()),
    }
}

/// The contents of a system image, which it reads in full. It shows how far it is.
pub(crate) fn image_contents(machine: &Machine, image: &HostPath, face: &dyn Face) -> Finding {
    /// A line `progress DONE TOTAL` of `image.py`.
    fn progress_of(line: &str) -> Option<(u64, u64)> {
        let (done, total) = line.strip_prefix("progress ")?.split_once(' ')?;
        Some((done.parse().ok()?, total.parse().ok()?))
    }

    let image = machine.at(image);
    if let Err(error) = fs::read_dir(&image) {
        return Finding::of_error(&image, &error);
    }
    let program = machine.at(&paths::image_builder(&paths::package_payload()));
    let child = machine
        .command("python3")
        .arg("-I")
        .arg(program)
        .arg("verify")
        .arg(&image)
        .arg("--progress")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let read = child.and_then(|mut child| {
        let mut wrong = Vec::new();
        if let Some(output) = child.stdout.take() {
            for_each_line(output, |line| match progress_of(line) {
                Some((done, total)) => face.progress(done, total),
                None => wrong.push(line.to_owned()),
            })?;
        }
        // What it says there is short, so it has not waited for this.
        Ok((wrong, child.wait_with_output()?))
    });
    match read {
        Ok((_, output)) if output.status.success() => Finding::Right,
        Ok((wrong, _)) if !wrong.is_empty() => differences(wrong.into_iter()),
        Ok((_, output)) => {
            let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            match why.strip_prefix("image.py: ") {
                // It has no list of its files that can be read.
                Some(why) => Finding::Wrong(why.to_owned()),
                None => Finding::Unknown(why),
            }
        }
        Err(error) => Finding::Unknown(format!("could not run python3: {error}")),
    }
}

/// The same for the image of the version before, which only root can enter unless it is the one in use too.
pub(crate) fn previous_contents(machine: &Machine, face: &dyn Face) -> Finding {
    let image = paths::previous_image();
    match fs::read_dir(machine.at(&image)) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            Finding::Unknown("that needs root".to_owned())
        }
        _ => image_contents(machine, &image, face),
    }
}

/// What makes Sugarplum a choice on the login screen.
pub(crate) fn login(machine: &Machine) -> Finding {
    let package = machine.at(&paths::package_payload());
    let mut wrong = Vec::new();
    for LoginFile { name, place } in paths::login_files() {
        let path = machine.at(&place);
        match (fs::read(package.join(name)), fs::read(&path)) {
            (Ok(expected), Ok(found)) if expected == found => {}
            (_, Err(error)) if error.kind() == io::ErrorKind::NotFound => {
                wrong.push(format!("{} is missing", path.display()));
            }
            (_, Err(error)) => wrong.push(format!("{}: {error}", path.display())),
            _ => wrong.push(format!("{} is another", path.display())),
        }
    }
    differences(wrong.into_iter())
}

/// Whether the login screen has to be restarted to know Sugarplum.
pub(crate) fn needs_restart(machine: &Machine) -> bool {
    let script = machine.at(&paths::install_script(&paths::package_payload()));
    machine
        .command("bash")
        .arg(script)
        .arg("restart-needed")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn differences(wrong: impl Iterator<Item = String>) -> Finding {
    let wrong: Vec<_> = wrong.collect();
    if wrong.is_empty() {
        return Finding::Right;
    }
    let mut text = wrong[..wrong.len().min(NAMED)].join("; ");
    if wrong.len() > NAMED {
        text += &format!("; and {} more", wrong.len() - NAMED);
    }
    Finding::Wrong(text)
}

/// The ID that the image in use says it has, at the start of its description. `None` if that is not one of ours.
fn image_in_use(machine: &Machine) -> io::Result<Option<ImageId>> {
    let mut start = String::new();
    File::open(machine.at(&paths::image_description(&paths::current_image())))?
        .take(100)
        .read_to_string(&mut start)?;
    Ok(start
        .strip_prefix(r#"{"format": 1, "id": ""#)
        .and_then(|rest| rest.split_once('"'))
        .map(|(id, _)| ImageId::new(id)))
}

/// Compares a file or a folder of the package with the installed one, which has the modes that `install.sh` gives.
fn compare(
    machine: &Machine,
    package: &Path,
    installed: &Path,
    name: &str,
    wrong: &mut Vec<String>,
) -> io::Result<()> {
    /// The error does not say where it was.
    fn at(path: &Path) -> impl Fn(io::Error) -> io::Error {
        move |error| io::Error::new(error.kind(), format!("{}: {error}", path.display()))
    }
    fn names(folder: &Path) -> io::Result<Vec<OsString>> {
        let mut names = fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort_unstable();
        Ok(names)
    }
    fn have_same_contents(mut one: File, mut other: File) -> io::Result<bool> {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        loop {
            left.clear();
            right.clear();
            one.by_ref().take(1 << 20).read_to_end(&mut left)?;
            other.by_ref().take(1 << 20).read_to_end(&mut right)?;
            if left != right {
                return Ok(false);
            }
            if left.is_empty() {
                return Ok(true);
            }
        }
    }

    let expected = fs::metadata(package).map_err(at(package))?;
    let found = match fs::symlink_metadata(installed) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            wrong.push(format!("{name} is missing"));
            return Ok(());
        }
        found => found.map_err(at(installed))?,
    };
    if expected.is_dir() != found.is_dir() || expected.is_file() != found.is_file() {
        wrong.push(format!("{name} is something else"));
        return Ok(());
    }
    let can_run = expected.is_dir() || expected.permissions().mode() & 0o100 != 0;
    let mode = if can_run { 0o755 } else { 0o644 };
    if found.permissions().mode() & 0o7777 != mode || found.uid() != machine.owner.user.as_raw() {
        wrong.push(format!(
            "{} has other permissions",
            if name.is_empty() { "the folder" } else { name }
        ));
    }
    if expected.is_file() {
        let is_same = expected.len() == found.len()
            && have_same_contents(
                File::open(package).map_err(at(package))?,
                File::open(installed).map_err(at(installed))?,
            )?;
        if !is_same {
            wrong.push(format!("{name} is another version"));
        }
        return Ok(());
    }
    let expected = names(package).map_err(at(package))?;
    let image_id = machine.at(&paths::image_id(&paths::installed_payload()));
    for extra in names(installed).map_err(at(installed))? {
        if expected.binary_search(&extra).is_err() && installed.join(&extra) != image_id {
            let extra = Path::new(name).join(&extra);
            wrong.push(format!("{} is not in the package", extra.display()));
        }
    }
    for each in expected {
        let name = Path::new(name).join(&each).display().to_string();
        compare(
            machine,
            &package.join(&each),
            &installed.join(&each),
            &name,
            wrong,
        )?;
    }
    Ok(())
}
