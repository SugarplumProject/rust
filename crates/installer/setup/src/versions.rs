//! The installed versions of Sugarplum, as `install.sh` leaves them: each is a folder, and links say which of them are needed.

use std::ffi::OsStr;
use std::fs;

use derive_more::Display;
use sugarplum_paths::{self as paths, HostPath};

use crate::inspect::ImageId;
use crate::machine::Machine;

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
    /// The system image that it needs.
    pub(crate) image: ImageId,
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

    /// The version in a folder, if it is a complete one.
    fn read(machine: &Machine, folder: &HostPath, id: Option<VersionId>) -> Option<Self> {
        let image = fs::read_to_string(machine.at(&paths::image_id(folder))).ok()?;
        let leads_here = |link: HostPath| match &id {
            Some(id) => fs::read_link(machine.at(&link))
                .is_ok_and(|target| target.file_name() == Some(OsStr::new(&id.0))),
            None => link == *folder,
        };
        Some(Self {
            image: ImageId::new(&image),
            is_in_use: leads_here(paths::installed_payload()),
            is_previous: leads_here(paths::previous_payload()),
            is_chosen: leads_here(paths::chosen_payload()),
            id,
        })
    }
}

/// All installed versions.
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
    versions.chain(others).collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::computer::{has_leftovers, has_spare_versions};
    use crate::testing::{Sandbox, installed_machine, new_machine};

    /// Adds a complete version whose image is there.
    fn add(sandbox: &Sandbox, id: &str, image: &str) {
        let folder = "root/opt/sugarplum";
        sandbox.write(
            &format!("{folder}/versions/{id}/image-id"),
            &format!("{image}\n"),
        );
        sandbox.write(&format!("{folder}/images/{image}/image.json"), "");
    }

    #[test]
    fn links_say_what_a_version_is() {
        let sandbox = installed_machine("versions");
        for (id, image) in [
            ("00000000000a", "aaaaaaaaaaaaaaaa"),
            ("00000000000b", "bbbbbbbbbbbbbbbb"),
        ] {
            add(&sandbox, id, image);
        }
        // Neither is a version.
        sandbox.write("root/opt/sugarplum/versions/00000000000c/bin/a", "?");
        sandbox.write("root/opt/sugarplum/versions/by-hand/image-id", "?");
        let all = || {
            let mut all: Vec<_> = installed(&sandbox.machine)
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
                .collect();
            all.sort();
            all
        };
        let version =
            |id: &str, in_use, previous, chosen| (id.to_owned(), in_use, previous, chosen);
        assert_eq!(
            all(),
            [
                version("000000000001", true, false, false),
                version("00000000000a", false, false, false),
                version("00000000000b", false, false, false),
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
                version("00000000000a", false, true, false),
                version("00000000000b", false, false, true),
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
        assert!(all[0].is_in_use && all[1].is_previous, "{all:?}");
        assert!(!has_leftovers(&sandbox.machine));
        assert!(!has_spare_versions(&sandbox.machine));
    }
}
