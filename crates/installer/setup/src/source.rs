//! Where the files of ours come from that are compared or installed.

use std::path::Path;

use sugarplum_paths::{self as paths, HostPath};

use crate::versions::VersionName;

/// Which payload it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// That of the package, which apt has put there.
    Package,
    /// A development version in a folder that the user named, with all files that the package's has. Its `install.sh` runs as root.
    Folder {
        folder: HostPath,
        /// What the installed version is called.
        name: Option<VersionName>,
    },
}

impl Source {
    pub(crate) fn folder(folder: &Path, name: Option<VersionName>) -> Self {
        Self::Folder {
            folder: HostPath::new(folder),
            name,
        }
    }

    pub(crate) fn payload(&self) -> HostPath {
        match self {
            Self::Package => paths::package_payload(),
            Self::Folder { folder, .. } => folder.clone(),
        }
    }

    /// The files without which it can't be installed.
    pub(crate) fn needed_files(payload: &HostPath) -> [HostPath; 4] {
        [
            paths::install_script(payload),
            paths::image_builder(payload),
            paths::payload_windowserver(payload),
            paths::darling_archive(payload),
        ]
    }

    /// The command that installs it, without the name of the program.
    pub(crate) fn update_command(&self) -> String {
        match self {
            Self::Package => "update".to_owned(),
            Self::Folder { folder, name } => {
                let folder = shell_word(&on_one_line(folder.as_ref()));
                let name = name
                    .as_ref()
                    .map_or_else(String::new, |name| format!(" --name {name}"));
                format!("update --from {folder}{name}")
            }
        }
    }

    /// What the version is called that is installed from it. That of the package has no name.
    pub(crate) const fn name(&self) -> Option<&VersionName> {
        match self {
            Self::Package => None,
            Self::Folder { name, .. } => name.as_ref(),
        }
    }

    pub(crate) const fn is_development(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }
}

/// A path for people, in which a control character is a question mark.
pub(crate) fn on_one_line(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.chars()
        .map(|character| {
            if character.is_control() {
                '?'
            } else {
                character
            }
        })
        .collect()
}

/// A text as it is typed in a shell, with quotes only if it needs them.
pub(crate) fn shell_word(text: &str) -> String {
    let is_usual =
        |character: char| character.is_alphanumeric() || "/._-+,:@%=".contains(character);
    if !text.is_empty() && text.chars().all(is_usual) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_can_be_typed() {
        for (folder, expected) in [
            ("/home/me/payload", "update --from /home/me/payload"),
            ("/home/me/a build", "update --from '/home/me/a build'"),
            ("/it's $HOME", r"update --from '/it'\''s $HOME'"),
            ("/a\nb\u{1b}[1m", "update --from '/a?b?[1m'"),
        ] {
            let source = Source::folder(folder.as_ref(), None);
            assert_eq!(source.update_command(), expected);
        }
        let source = Source::folder("/a".as_ref(), "issue-1".parse().ok());
        assert_eq!(source.update_command(), "update --from /a --name issue-1");
        assert_eq!(Source::Package.update_command(), "update");
    }
}
