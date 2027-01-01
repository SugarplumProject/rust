//! What is installed, and whether it is as it should be. This changes nothing, and needs no root.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

use derive_more::{AsRef, Display};
use sugarplum_installer_apple_media::{Difference, Error, Options, Progress, Property, verify};
use sugarplum_paths::{self as paths, HostPath, LoginFile};
use zeroize::Zeroizing;

use crate::face::{Face, Unfinished};
use crate::installer::for_each_line;
use crate::machine::Machine;
use crate::source::{Source, on_one_line};
use crate::versions;

/// So many things that are wrong are named.
const NAMED: usize = 5;

/// Which system image it is: a hash of what it is made of, by `image.py`.
#[derive(AsRef, Clone, Debug, Display, PartialEq, Eq)]
#[as_ref(str)]
pub(crate) struct ImageId(String);

impl ImageId {
    /// The one in a text that has nothing else but white space.
    pub(crate) fn new(text: &str) -> Self {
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

/// Our files, which are right if they are those of `source`.
pub(crate) fn files(machine: &Machine, source: &Source) -> Finding {
    let given = machine.at(&source.payload());
    let link = machine.at(&paths::installed_payload());
    // What is compared has no links but this one.
    let installed = match fs::canonicalize(&link) {
        Ok(installed) => installed,
        Err(error) => return Finding::of_error(&link, &error),
    };
    let mut wrong = Vec::new();
    match compare(machine, &given, &installed, "", &mut wrong) {
        Ok(()) => differences(wrong.into_iter()),
        Err(error) => Finding::Wrong(error.to_string()),
    }
}

/// The folder that the installed files came from, if they are a development version. It is for people, since its characters are made harmless.
pub(crate) fn development(machine: &Machine) -> Option<String> {
    development_of(machine, &paths::installed_payload())
}

/// The same for any installed version.
pub(crate) fn development_of(machine: &Machine, payload: &HostPath) -> Option<String> {
    /// No path is longer.
    const MAX_PATH: u64 = 4096;

    let path = machine.at(&paths::development(payload));
    let mut text = Vec::new();
    match File::open(path).and_then(|file| file.take(MAX_PATH).read_to_end(&mut text)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        // It is there, whatever it says.
        Err(_) => text.clear(),
        Ok(_) => {}
    }
    let line = text.split(|&byte| byte == b'\n').next().unwrap_or_default();
    Some(if line.is_empty() {
        "an unknown folder".to_owned()
    } else {
        on_one_line(Path::new(OsStr::from_bytes(line)))
    })
}

/// What the installed files say about where they came from, which is right if that is `source`.
pub(crate) fn origin(machine: &Machine, source: &Source) -> Finding {
    let wanted = match source {
        Source::Package => None,
        Source::Folder { folder, .. } => Some(on_one_line(&machine.at(folder))),
    };
    // A slash more or less is no other folder.
    if development(machine).as_deref().map(Path::new) == wanted.as_deref().map(Path::new) {
        Finding::Right
    } else {
        Finding::Wrong("the installed files say that they came from elsewhere".to_owned())
    }
}

/// Which version is in use, which is right if it is called as `source` says and is not a temporary one.
pub(crate) fn version(machine: &Machine, source: &Source) -> Finding {
    if fs::symlink_metadata(machine.at(&paths::chosen_payload())).is_ok() {
        return Finding::Wrong("a temporary version is in use".to_owned());
    }
    let name = versions::read_name(machine, &paths::installed_payload());
    if name.as_ref() == source.name() {
        Finding::Right
    } else {
        let name = name.map_or_else(|| "no name".to_owned(), |name| format!("the name {name}"));
        Finding::Wrong(format!("the installed version has {name}"))
    }
}

/// The installed files of a development version, whose folder can be another one by now. So this only looks whether those are there that
/// every version has, and can be read.
pub(crate) fn development_files(machine: &Machine) -> Finding {
    let payload = paths::installed_payload();
    let folder = machine.at(&payload);
    // The compositor is in two of the lists.
    let files: BTreeSet<_> = Source::needed_files(&payload)
        .iter()
        .chain(&paths::payload_programs(&payload))
        .map(|file| machine.at(file))
        .chain(paths::login_files().map(|file| folder.join(file.name)))
        .collect();
    differences(files.iter().filter_map(|path| {
        // Opening something else could wait forever.
        let found = fs::symlink_metadata(path).and_then(|metadata| {
            if metadata.is_file() {
                File::open(path).map(|_| true)
            } else {
                Ok(false)
            }
        });
        match found {
            Ok(true) => None,
            Ok(false) => Some(format!("{} is something else", path.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Some(format!("{} is missing", path.display()))
            }
            Err(error) => Some(format!("{}: {error}", path.display())),
        }
    }))
}

/// The system image in use, which is right if it is the one that `source` and Apple's files give. Its contents are not read.
pub(crate) fn image(machine: &Machine, source: &Source) -> Finding {
    let link = machine.at(&paths::current_image());
    let current = match image_in_use(machine) {
        Ok(Some(id)) => id,
        Ok(None) => return Finding::Wrong("the system image is not one of Sugarplum's".to_owned()),
        Err(error) => return Finding::of_error(&link, &error),
    };
    let payload = source.payload();
    let output = machine
        .command("python3")
        .arg("-I")
        .arg(machine.at(&paths::image_builder(&payload)))
        .arg("id")
        .arg("--payload")
        .arg(machine.at(&payload))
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
            "the system image is {current}, and Sugarplum's files give {wanted}"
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

/// The contents of a system image, which it reads in full, with the `image.py` of `payload`. It shows how far it is.
pub(crate) fn image_contents(
    machine: &Machine,
    payload: &HostPath,
    image: &HostPath,
    face: &dyn Face,
) -> Finding {
    /// A line `progress DONE TOTAL` of `image.py`.
    fn progress_of(line: &str) -> Option<(u64, u64)> {
        let (done, total) = line.strip_prefix("progress ")?.split_once(' ')?;
        Some((done.parse().ok()?, total.parse().ok()?))
    }

    let image = machine.at(image);
    if let Err(error) = fs::read_dir(&image) {
        return Finding::of_error(&image, &error);
    }
    let program = machine.at(&paths::image_builder(payload));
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

/// The same for the image of the version before, which only root can enter unless it is the one in use too. As in a rollback, its own
/// `image.py` does it.
pub(crate) fn previous_contents(machine: &Machine, face: &dyn Face) -> Finding {
    let image = paths::previous_image();
    let payload = paths::previous_payload();
    match fs::read_dir(machine.at(&image)) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            Finding::Unknown("that needs root".to_owned())
        }
        _ if !machine.at(&paths::image_builder(&payload)).is_file() => {
            Finding::Wrong("its image.py is missing".to_owned())
        }
        _ => image_contents(machine, &payload, &image, face),
    }
}

/// What makes Sugarplum a choice on the login screen, which is right if it is that of `payload`.
pub(crate) fn login(machine: &Machine, payload: &HostPath) -> Finding {
    let payload = machine.at(payload);
    let mut wrong = Vec::new();
    for LoginFile { name, place } in paths::login_files() {
        let path = machine.at(&place);
        match (fs::read(payload.join(name)), fs::read(&path)) {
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

/// Whether the switch to the version in use went to its end: a session can start, with the files for the login screen of that version.
pub(crate) fn is_switched(machine: &Machine) -> bool {
    is_complete(machine).is_right() && login(machine, &paths::installed_payload()).is_right()
}

/// Whether the login screen has to be restarted to know Sugarplum. The `install.sh` of `payload` says so.
pub(crate) fn needs_restart(machine: &Machine, payload: &HostPath) -> bool {
    let script = machine.at(&paths::install_script(payload));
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

/// Compares a given file or folder of ours with the installed one, which has the modes that `install.sh` gives. `name` is empty for the
/// whole payload.
fn compare(
    machine: &Machine,
    given: &Path,
    installed: &Path,
    name: &str,
    wrong: &mut Vec<String>,
) -> io::Result<()> {
    /// The error does not say where it was.
    fn at(path: &Path) -> impl Fn(io::Error) -> io::Error {
        move |error| io::Error::new(error.kind(), format!("{}: {error}", path.display()))
    }
    /// Without what `install.sh` adds to a payload. A given one has that too if it is a copy of an installed one.
    fn names(folder: &Path, is_payload: bool) -> io::Result<Vec<OsString>> {
        let mut names = fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        if is_payload {
            let payload = HostPath::new(folder);
            let added = [
                paths::image_id(&payload),
                paths::development(&payload),
                paths::version_name(&payload),
            ];
            names.retain(|name| added.iter().all(|path| folder.join(name) != path.as_ref()));
        }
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

    let expected = fs::metadata(given).map_err(at(given))?;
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
                File::open(given).map_err(at(given))?,
                File::open(installed).map_err(at(installed))?,
            )?;
        if !is_same {
            wrong.push(format!("{name} is another version"));
        }
        return Ok(());
    }
    let is_payload = name.is_empty();
    let expected = names(given, is_payload).map_err(at(given))?;
    for extra in names(installed, is_payload).map_err(at(installed))? {
        if expected.binary_search(&extra).is_err() {
            let extra = Path::new(name).join(&extra);
            wrong.push(format!("{} is not one of these files", extra.display()));
        }
    }
    for each in expected {
        let name = Path::new(name).join(&each).display().to_string();
        compare(
            machine,
            &given.join(&each),
            &installed.join(&each),
            &name,
            wrong,
        )?;
    }
    Ok(())
}
