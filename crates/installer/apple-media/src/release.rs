//! Which files of a macOS release are unpacked, where they go, and what they have to be.

use std::borrow::Cow;

use derive_more::Display;
use uuid::Uuid;

use crate::tree::{Hash, TreeSignature};

mod big_sur;

pub use big_sur::BIG_SUR;

/// A version of macOS.
#[derive(Clone, Debug, Display, PartialEq, Eq)]
#[display("{version} ({build})")]
pub struct MacOsVersion {
    /// The version that a user sees, such as `11.7.11`.
    pub version: Cow<'static, str>,
    /// The build, such as `20G1443`, which no other version has.
    pub build: Cow<'static, str>,
}

/// What is taken from an installer of one version of macOS.
#[derive(Clone, Debug)]
pub struct Release<'a> {
    /// The version that the installer has to have.
    pub version: MacOsVersion,
    /// The folders that are written.
    pub trees: &'a [Tree<'a>],
}

/// A folder of the output.
#[derive(Clone, Debug)]
pub struct Tree<'a> {
    /// Its name.
    pub name: &'a str,
    /// Whether it is only written if the caller wants the [extras](crate::Options::extras).
    pub extra: bool,
    /// Whether its signature goes in `NAME.sig` next to it.
    pub signature_file: bool,
    /// Where in it a file goes.
    pub layout: Layout<'a>,
    /// What it has. The installer has to have something for each of them.
    pub rules: &'a [Rule<'a>],
    /// What it has to be.
    pub pins: &'a [Pin<'a>],
}

/// Where in a [`Tree`] a file goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout<'a> {
    /// The path that it has on macOS.
    AsOnMacOs,
    /// The path that it has in this folder on macOS.
    Below(&'a str),
    /// Its name, without a folder.
    Flat,
}

/// Files and links of macOS. Their paths have no `/` in front. No folder is made that stays empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule<'a> {
    /// All that is in this folder and the folders in it.
    Folder(&'a str),
    /// The file or link with this path.
    Item(&'a str),
    /// What is directly in a folder and whose name ends in `ending`.
    Files {
        /// The folder.
        folder: &'a str,
        /// The end of the names.
        ending: &'a str,
    },
    /// The resources of a framework, with the two links that lead to them: `Resources` and `Versions/Current`.
    Resources {
        /// The framework.
        framework: &'a str,
        /// Which of its versions has the resources.
        version: &'a str,
    },
}

/// What a part of a [`Tree`] has to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin<'a> {
    /// All of the tree has this signature.
    Tree(TreeSignature),
    /// A folder in it has this signature.
    Folder(&'a str, TreeSignature),
    /// A file in it has this hash.
    File(&'a str, Hash),
    /// A file in it is this dyld shared cache.
    SharedCache {
        /// The file.
        path: &'a str,
        /// How many bytes it has.
        size: u64,
        /// The UUID in its header.
        uuid: Uuid,
        /// The hash of all of it.
        hash: Hash,
    },
}

/// What a path has to be to go in a tree.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pattern {
    Exactly(String),
    /// In this folder, whose name ends in a slash here, or in a folder in it.
    Below(String),
    /// Directly in this folder, and with this end.
    In(String, String),
}

/// What is looked for in the installer: a [`Rule`], or one of the parts of one that has several.
#[derive(Clone, Debug)]
pub(crate) struct Wanted<'a> {
    /// The index of its tree in [`Release::trees`].
    pub(crate) tree: usize,
    pub(crate) tree_name: &'a str,
    layout: Layout<'a>,
    pattern: Pattern,
}

impl Wanted<'_> {
    pub(crate) fn matches(&self, path: &str) -> bool {
        match &self.pattern {
            Pattern::Exactly(wanted) => path == wanted,
            Pattern::Below(folder) => path.starts_with(folder.as_str()),
            Pattern::In(folder, ending) => path
                .strip_prefix(folder.as_str())
                .is_some_and(|name| !name.contains('/') && name.ends_with(ending.as_str())),
        }
    }

    /// Where in its tree a path goes that it [matches](Self::matches), or `None` if the tree has no place for it.
    pub(crate) fn place<'p>(&self, path: &'p str) -> Option<&'p str> {
        match self.layout {
            Layout::AsOnMacOs => Some(path),
            Layout::Below(folder) => path.strip_prefix(folder)?.strip_prefix('/'),
            Layout::Flat => path.rsplit('/').next(),
        }
    }

    /// What to call it if the installer does not have it.
    pub(crate) fn describe(&self) -> String {
        match &self.pattern {
            Pattern::Exactly(path) => path.clone(),
            Pattern::Below(folder) => format!("{folder}…"),
            Pattern::In(folder, ending) => format!("{folder}*{ending}"),
        }
    }
}

impl Tree<'_> {
    /// Whether the pins say what is at a path, or need a folder there.
    pub(crate) fn pins_path(&self, path: &str) -> bool {
        let is_in = |path: &str, folder: &str| {
            path.strip_prefix(folder)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        // Signatures leave these out, so nothing says what they are. Apple ships none.
        if path.rsplit('/').next() == Some(".DS_Store") {
            return false;
        }
        self.pins.iter().any(|pin| match *pin {
            Pin::Tree(_) => true,
            Pin::Folder(folder, _) => is_in(path, folder) || is_in(folder, path),
            Pin::File(file, _) | Pin::SharedCache { path: file, .. } => is_in(file, path),
        })
    }
}

impl<'a> Release<'a> {
    /// The trees that are written, with their indexes.
    pub(crate) fn trees(&self, extras: bool) -> impl Iterator<Item = (usize, &'a Tree<'a>)> {
        self.trees
            .iter()
            .enumerate()
            .filter(move |(_, tree)| extras || !tree.extra)
    }

    /// Everything to look for.
    pub(crate) fn wanted(&self, extras: bool) -> Vec<Wanted<'a>> {
        let mut all = Vec::new();
        for (index, tree) in self.trees(extras) {
            let mut add = |pattern| {
                all.push(Wanted {
                    tree: index,
                    tree_name: tree.name,
                    layout: tree.layout,
                    pattern,
                })
            };
            for rule in tree.rules {
                match *rule {
                    Rule::Folder(folder) => add(Pattern::Below(format!("{folder}/"))),
                    Rule::Item(path) => add(Pattern::Exactly(path.to_owned())),
                    Rule::Files { folder, ending } => {
                        add(Pattern::In(format!("{folder}/"), ending.to_owned()))
                    }
                    Rule::Resources { framework, version } => {
                        add(Pattern::Exactly(format!("{framework}/Resources")));
                        add(Pattern::Exactly(format!("{framework}/Versions/Current")));
                        add(Pattern::Below(format!(
                            "{framework}/Versions/{version}/Resources/"
                        )));
                    }
                }
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREES: &[Tree<'_>] = &[
        Tree {
            name: "main",
            extra: false,
            signature_file: true,
            layout: Layout::Below("System/Library"),
            rules: &[
                Rule::Folder("System/Library/Fonts"),
                Rule::Files {
                    folder: "System/Library/Formats",
                    ending: ".dylib",
                },
                Rule::Resources {
                    framework: "System/Library/A.framework",
                    version: "C",
                },
            ],
            pins: &[],
        },
        Tree {
            name: "more",
            extra: true,
            signature_file: false,
            layout: Layout::Flat,
            rules: &[Rule::Item("usr/libexec/lsd")],
            pins: &[],
        },
    ];

    fn place(path: &str, extras: bool) -> Option<(usize, String)> {
        let release = Release {
            version: MacOsVersion {
                version: "1".into(),
                build: "1A1".into(),
            },
            trees: TREES,
        };
        let wanted = release.wanted(extras);
        let mut matching = wanted.iter().filter(|wanted| wanted.matches(path));
        let found = matching.next()?;
        assert!(matching.next().is_none(), "{path} matches twice");
        Some((found.tree, found.place(path).unwrap().to_owned()))
    }

    #[test]
    fn rules_take_what_they_name() {
        for (path, to) in [
            ("System/Library/Fonts/a.ttf", "Fonts/a.ttf"),
            ("System/Library/Fonts/b/c.ttf", "Fonts/b/c.ttf"),
            ("System/Library/Formats/x.dylib", "Formats/x.dylib"),
            (
                "System/Library/A.framework/Resources",
                "A.framework/Resources",
            ),
            (
                "System/Library/A.framework/Versions/Current",
                "A.framework/Versions/Current",
            ),
            (
                "System/Library/A.framework/Versions/C/Resources/a/b",
                "A.framework/Versions/C/Resources/a/b",
            ),
        ] {
            assert_eq!(place(path, false), Some((0, to.to_owned())), "{path}");
        }
        for path in [
            "System/Library/Fonts",
            "System/Library/Fonts2/a.ttf",
            "x/System/Library/Fonts/a.ttf",
            "System/Library/Formats/x/y.dylib",
            "System/Library/Formats/x.txt",
            "System/Library/A.framework/Versions/A/Resources/a",
            "System/Library/A.framework/Versions/C/Resources",
        ] {
            assert_eq!(place(path, true), None, "{path}");
        }
    }

    #[test]
    fn extras_are_only_taken_if_they_are_wanted() {
        assert_eq!(place("usr/libexec/lsd", false), None);
        assert_eq!(place("usr/libexec/lsd", true), Some((1, "lsd".to_owned())));
    }
}
