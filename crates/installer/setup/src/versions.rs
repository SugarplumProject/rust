//! The installed versions of Sugarplum, as `install.sh` leaves them: each is a folder, and links say which of them are needed.

use std::cmp::Reverse;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::process::Stdio;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use derive_more::{AsRef, Display, Into};
use serde::{Deserialize, Serialize};
use sugarplum_paths::{self as paths, HostPath};

use crate::inspect::{self, ImageId};
use crate::machine::Machine;

/// What a version is called, so that it stays when others are installed and can be found again.
#[derive(AsRef, Clone, Debug, Deserialize, Display, Into, PartialEq, Eq, Serialize)]
#[as_ref(str)]
#[serde(try_from = "String", into = "String")]
pub struct VersionName(String);

/// An installed version as the user names it: by its name, which means the newest of that name, or by its ID.
#[derive(AsRef, Clone, Debug, Display, PartialEq, Eq)]
#[as_ref(str)]
pub struct VersionKey(String);

/// Why a text is no name of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "a name has up to 100 letters, digits and . _ / + - and begins with a letter or a digit. It is not 12 digits from 0 to f, which are an ID"
)]
pub struct InvalidName;

/// Why a text is neither the name nor the ID of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no version can have this name or ID. `sugarplum versions` lists those that are installed")]
pub struct InvalidKey;

/// Whether it can be a name or an ID. `install.sh` has the same rule.
fn is_key(text: &str) -> bool {
    let is_letter = |byte: u8| byte.is_ascii_alphanumeric();
    text.len() <= 100
        && text.bytes().next().is_some_and(is_letter)
        && text
            .bytes()
            .all(|byte| is_letter(byte) || b"._/+-".contains(&byte))
}

impl FromStr for VersionName {
    type Err = InvalidName;

    fn from_str(text: &str) -> Result<Self, InvalidName> {
        if is_key(text) && VersionId::new(text).is_none() {
            Ok(Self(text.to_owned()))
        } else {
            Err(InvalidName)
        }
    }
}

impl TryFrom<String> for VersionName {
    type Error = InvalidName;

    fn try_from(text: String) -> Result<Self, InvalidName> {
        text.parse()
    }
}

impl FromStr for VersionKey {
    type Err = InvalidKey;

    fn from_str(text: &str) -> Result<Self, InvalidKey> {
        if is_key(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(InvalidKey)
        }
    }
}

/// Which installed version it is, which is the name of its folder too.
#[derive(Clone, Debug, Display, PartialEq, Eq)]
pub(crate) struct VersionId(String);

impl VersionId {
    /// How many hexadecimal digits it has.
    const LENGTH: usize = 12;

    pub(crate) fn new(text: &str) -> Option<Self> {
        let is_digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        (text.len() == Self::LENGTH && text.bytes().all(is_digit)).then(|| Self(text.to_owned()))
    }

    fn of_folder(name: &OsStr) -> Option<Self> {
        name.to_str().and_then(Self::new)
    }
}

/// An installed version that is complete.
#[derive(Clone, Debug)]
pub(crate) struct Version {
    /// An installation from before there were versions has none. The next setup gives it one.
    pub(crate) id: Option<VersionId>,
    pub(crate) name: Option<VersionName>,
    /// The folder that it came from, if it is a development version. It is for people.
    pub(crate) development: Option<String>,
    /// When it was installed.
    pub(crate) installed: SystemTime,
    /// The system image that it needs.
    pub(crate) image: ImageId,
    /// Whether that image is there.
    pub(crate) has_image: bool,
    pub(crate) is_in_use: bool,
    /// Whether a rollback goes to it.
    pub(crate) is_previous: bool,
    /// Whether it is in use again after the temporary one that is in use now.
    pub(crate) is_chosen: bool,
}

impl Version {
    /// Whether `install.sh` may remove it to make space.
    pub(crate) const fn is_spare(&self) -> bool {
        !(self.is_in_use || self.is_previous || self.is_chosen)
    }

    /// Whether it is the one or one of those that the user names so.
    pub(crate) fn is(&self, key: &VersionKey) -> bool {
        self.id.as_ref().is_some_and(|id| id.0 == key.0)
            || self.name.as_ref().is_some_and(|name| name.0 == key.0)
    }

    /// Its name and its ID, for people.
    pub(crate) fn title(&self) -> String {
        let name = self
            .name
            .as_ref()
            .map_or_else(|| "no name".to_owned(), ToString::to_string);
        match &self.id {
            Some(id) => format!("{name} ({id})"),
            None => name,
        }
    }

    /// When it was installed, for people.
    pub(crate) fn date(&self, machine: &Machine) -> Option<String> {
        let seconds = self.installed.duration_since(UNIX_EPOCH).ok()?.as_secs();
        let output = machine
            .command("date")
            .args([&format!("--date=@{seconds}"), "+%-d %B %Y at %H:%M"])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let date = String::from_utf8(output.stdout).ok()?;
        output.status.success().then(|| date.trim().to_owned())
    }

    /// The version in a folder, if it is a complete one.
    fn read(machine: &Machine, folder: &HostPath, id: Option<VersionId>) -> Option<Self> {
        // Written when it was installed, and never again.
        let image_id = machine.at(&paths::image_id(folder));
        let image = ImageId::new(&fs::read_to_string(&image_id).ok()?);
        let installed = fs::metadata(&image_id).ok()?.modified().ok()?;
        let leads_here = |link: HostPath| match &id {
            Some(id) => fs::read_link(machine.at(&link))
                .is_ok_and(|target| target.file_name() == Some(OsStr::new(&id.0))),
            None => link == *folder,
        };
        Some(Self {
            name: read_name(machine, folder),
            development: inspect::development_of(machine, folder),
            installed,
            // Only root can look into it if it is not in use.
            has_image: machine.at(&paths::installed_image(image.as_ref())).is_dir(),
            image,
            is_in_use: leads_here(paths::installed_payload()),
            is_previous: leads_here(paths::previous_payload()),
            is_chosen: leads_here(paths::chosen_payload()),
            id,
        })
    }
}

/// What an installed payload is called. A name that `install.sh` would not give is none, as it is none for that.
pub(crate) fn read_name(machine: &Machine, payload: &HostPath) -> Option<VersionName> {
    let mut text = String::new();
    File::open(machine.at(&paths::version_name(payload)))
        .and_then(|file| file.take(200).read_to_string(&mut text))
        .ok()?;
    text.lines().next()?.parse().ok()
}

/// What the user can name one of these versions with: its name, unless a newer one has it too.
pub(crate) fn key(versions: &[Version], version: &Version) -> Option<VersionKey> {
    let newest = versions
        .iter()
        .find(|each| each.name.is_some() && each.name == version.name);
    match (newest, &version.name) {
        (Some(newest), Some(name)) if newest.id == version.id => Some(VersionKey(name.0.clone())),
        _ => version.id.as_ref().map(|id| VersionKey(id.0.clone())),
    }
}

/// All installed versions, the newest first.
pub(crate) fn installed(machine: &Machine) -> Vec<Version> {
    let entries = fs::read_dir(machine.at(&paths::installed_versions()))
        .into_iter()
        .flatten()
        .flatten();
    let ids = entries.filter_map(|entry| VersionId::of_folder(&entry.file_name()));
    let versions =
        ids.filter_map(|id| Version::read(machine, &paths::installed_version(&id.0), Some(id)));
    // These are folders in an installation from before there were versions.
    let others = [paths::installed_payload(), paths::previous_payload()]
        .into_iter()
        .filter(|payload| {
            fs::symlink_metadata(machine.at(payload)).is_ok_and(|metadata| metadata.is_dir())
        })
        .filter_map(|payload| Version::read(machine, &payload, None));
    let mut all: Vec<_> = versions.chain(others).collect();
    all.sort_by_key(|version| Reverse(version.installed));
    all
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::computer::{has_leftovers, has_spare_versions};
    use crate::testing::{add_version, installed_machine, new_machine};

    #[test]
    fn links_say_what_a_version_is() {
        let sandbox = installed_machine("versions");
        for (id, image, seconds) in [
            ("00000000000a", "aaaaaaaaaaaaaaaa", 100),
            ("00000000000b", "bbbbbbbbbbbbbbbb", 200),
        ] {
            add_version(&sandbox, id, image, None, seconds);
        }
        // Neither is a version.
        sandbox.write("root/opt/sugarplum/versions/00000000000c/bin/a", "?");
        sandbox.write("root/opt/sugarplum/versions/by-hand/image-id", "?");
        let all = || {
            installed(&sandbox.machine)
                .iter()
                .map(|version| {
                    let id = version.id.as_ref().unwrap().to_string();
                    (
                        id,
                        version.is_in_use,
                        version.is_previous,
                        version.is_chosen,
                    )
                })
                .collect::<Vec<_>>()
        };
        let version =
            |id: &str, in_use, previous, chosen| (id.to_owned(), in_use, previous, chosen);
        assert_eq!(
            all(),
            [
                version("000000000001", true, false, false),
                version("00000000000b", false, false, false),
                version("00000000000a", false, false, false),
            ]
        );
        assert!(has_spare_versions(&sandbox.machine));
        // The images of all of them are needed.
        assert!(!has_leftovers(&sandbox.machine));
        for (link, id) in [
            (paths::previous_payload(), "00000000000a"),
            (paths::chosen_payload(), "00000000000b"),
        ] {
            symlink(format!("versions/{id}"), sandbox.machine.at(&link)).unwrap();
        }
        assert_eq!(
            all(),
            [
                version("000000000001", true, false, false),
                version("00000000000b", false, false, true),
                version("00000000000a", false, true, false),
            ]
        );
        assert!(!has_spare_versions(&sandbox.machine));
    }

    #[test]
    fn an_older_installation_has_versions_without_an_id() {
        let sandbox = new_machine("versions-older");
        for (folder, image) in [
            ("payload", "aaaaaaaaaaaaaaaa"),
            ("payload.previous", "bbbbbbbbbbbbbbbb"),
        ] {
            let folder = format!("root/opt/sugarplum/{folder}");
            sandbox.write(&format!("{folder}/image-id"), image);
            sandbox.write(&format!("root/opt/sugarplum/images/{image}/image.json"), "");
        }
        let all = installed(&sandbox.machine);
        assert!(all.iter().all(|version| version.id.is_none()), "{all:?}");
        for version in &all {
            let is_in_use = version.image.as_ref() == "aaaaaaaaaaaaaaaa";
            assert_eq!(version.is_in_use, is_in_use, "{version:?}");
            assert_eq!(version.is_previous, !is_in_use, "{version:?}");
        }
        assert!(!has_leftovers(&sandbox.machine));
        assert!(!has_spare_versions(&sandbox.machine));
    }

    #[test]
    fn a_name_is_no_id_and_has_usual_characters() {
        for name in ["a", "issue-289", "feature/b.c_d+e", "9", "0123456789abc"] {
            assert!(name.parse::<VersionName>().is_ok(), "{name}");
            assert!(name.parse::<VersionKey>().is_ok(), "{name}");
        }
        let long = "a".repeat(100);
        assert!(long.parse::<VersionName>().is_ok());
        for name in [
            "",
            "-a",
            "/a",
            ".a",
            "a b",
            "a\n",
            "\u{e4}",
            &format!("{long}a"),
        ] {
            assert_eq!(name.parse::<VersionName>(), Err(InvalidName), "{name}");
            assert_eq!(name.parse::<VersionKey>(), Err(InvalidKey), "{name}");
        }
        assert_eq!("0123456789ab".parse::<VersionName>(), Err(InvalidName));
        assert!("0123456789ab".parse::<VersionKey>().is_ok());
    }

    #[test]
    fn a_name_means_the_newest_version() {
        let sandbox = new_machine("versions-names");
        for (id, name, seconds) in [
            ("00000000000a", Some("one"), 100),
            ("00000000000b", Some("one"), 200),
            ("00000000000c", Some("two"), 300),
            ("00000000000d", None, 400),
            // As if somebody had changed the file.
            ("00000000000e", Some("\u{1b}[2J"), 500),
        ] {
            add_version(&sandbox, id, "aaaaaaaaaaaaaaaa", name, seconds);
        }
        let all = installed(&sandbox.machine);
        let keys: Vec<_> = all
            .iter()
            .map(|version| key(&all, version).unwrap().to_string())
            .collect();
        assert_eq!(
            keys,
            ["00000000000e", "00000000000d", "two", "one", "00000000000a"]
        );
        let titles: Vec<_> = all.iter().map(Version::title).collect();
        assert_eq!(titles[0], "no name (00000000000e)");
        assert_eq!(titles[3], "one (00000000000b)");
        let found = |key: &str| {
            let key = key.parse().unwrap();
            all.iter().filter(|version| version.is(&key)).count()
        };
        assert_eq!(
            [
                found("one"),
                found("two"),
                found("00000000000a"),
                found("three")
            ],
            [2, 1, 1, 0]
        );
    }
}
