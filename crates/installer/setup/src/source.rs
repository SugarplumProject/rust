//! Where the files of ours come from that are compared or installed.

use std::path::Path;

use sugarplum_paths::{self as paths, HostPath};

/// Which payload it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// That of the package, which apt has put there.
    Package,
    /// A development version in a folder that the user named, with all files that the package's has. Its `install.sh` runs as root.
    Folder(HostPath),
}

impl Source {
    /// The one that a request names, or the package's.
    pub(crate) fn new(folder: Option<&Path>) -> Self {
        folder.map_or(Self::Package, |folder| Self::Folder(HostPath::new(folder)))
    }

    pub(crate) fn payload(&self) -> HostPath {
        match self {
            Self::Package => paths::package_payload(),
            Self::Folder(folder) => folder.clone(),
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
            Self::Folder(folder) => {
                format!(
                    "update --from {}",
                    shell_word(&on_one_line(folder.as_ref()))
                )
            }
        }
    }

    pub(crate) const fn is_development(&self) -> bool {
        matches!(self, Self::Folder(_))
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
            let source = Source::new(Some(folder.as_ref()));
            assert_eq!(source.update_command(), expected);
        }
        assert_eq!(Source::new(None).update_command(), "update");
    }
}
