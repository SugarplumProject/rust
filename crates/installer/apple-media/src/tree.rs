//! What a folder has, and its signature.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;

use derive_more::Display;
use sha2::{Digest, Sha256};

use crate::path::RelativePath;

/// The SHA-256 of a file.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hash([u8; 32]);

impl Hash {
    /// The hash that 64 hexadecimal digits stand for, or `None` if the text is something else.
    #[must_use]
    pub const fn from_hex(text: &str) -> Option<Self> {
        const fn digit(byte: u8) -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                _ => None,
            }
        }
        let text = text.as_bytes();
        if text.len() != 64 {
            return None;
        }
        let mut bytes = [0; 32];
        let mut index = 0;
        while index < bytes.len() {
            let (Some(high), Some(low)) = (digit(text[2 * index]), digit(text[2 * index + 1]))
            else {
                return None;
            };
            bytes[index] = high << 4 | low;
            index += 1;
        }
        Some(Self(bytes))
    }

    pub(crate) fn finish(hasher: Sha256) -> Self {
        Self(hasher.finalize().into())
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The signature of a folder: a hash of every path in it, whether it is a folder, a file or a link, what each link leads to, and the
/// contents of each file and whether it can be run.
///
/// It is the one that `harness/tools/tree-sig.py` and `runtime/image.py` make, which take it from the `.sig` file next to a folder.
#[derive(Clone, Copy, Debug, Display, PartialEq, Eq, Hash)]
pub struct TreeSignature(pub Hash);

/// Something in a [`Folder`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Folder(Folder),
    File {
        hash: Hash,
        size: u64,
        executable: bool,
    },
    Link {
        target: String,
    },
}

/// A folder, with what is in it by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folder(BTreeMap<String, Node>);

/// Something else is at a path, or a file or link is where it needs a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Taken;

impl Folder {
    /// Puts a file or link at a path, with the folders that lead to it.
    pub(crate) fn insert(&mut self, path: &RelativePath, node: Node) -> Result<(), Taken> {
        let mut folder = self;
        let mut names = path.names().peekable();
        while let Some(name) = names.next() {
            let entry = folder.0.entry(name.to_owned());
            if names.peek().is_none() {
                return match entry {
                    Entry::Vacant(place) => {
                        place.insert(node);
                        Ok(())
                    }
                    Entry::Occupied(_) => Err(Taken),
                };
            }
            match entry.or_insert_with(|| Node::Folder(Self::default())) {
                Node::Folder(inner) => folder = inner,
                Node::File { .. } | Node::Link { .. } => return Err(Taken),
            }
        }
        Err(Taken)
    }

    /// What is at a path.
    pub(crate) fn get(&self, path: &RelativePath) -> Option<&Node> {
        let mut names = path.names();
        let last = names.next_back()?;
        let mut folder = self;
        for name in names {
            match folder.0.get(name)? {
                Node::Folder(inner) => folder = inner,
                Node::File { .. } | Node::Link { .. } => return None,
            }
        }
        folder.0.get(last)
    }

    /// Calls `visit` with the path of everything in it, each folder before what it has.
    pub(crate) fn walk<E>(
        &self,
        visit: &mut impl FnMut(&str, &Node) -> Result<(), E>,
    ) -> Result<(), E> {
        fn walk<E>(
            folder: &Folder,
            prefix: &str,
            visit: &mut impl FnMut(&str, &Node) -> Result<(), E>,
        ) -> Result<(), E> {
            for (name, node) in &folder.0 {
                let path = format!("{prefix}{name}");
                visit(&path, node)?;
                if let Node::Folder(inner) = node {
                    walk(inner, &format!("{path}/"), visit)?;
                }
            }
            Ok(())
        }
        walk(self, "", visit)
    }

    pub(crate) fn signature(&self) -> TreeSignature {
        /// The order is that of Python's `os.walk` with sorted names: a folder, its files and links, and then each folder in it. Rust
        /// compares strings by their UTF-8, which is the order of their characters, like Python's.
        fn sign(folder: &Folder, path: &str, prefix: &str, hasher: &mut Sha256) {
            hasher.update(format!("D {path}\0"));
            // `tree-sig.py` leaves these out, because Finder makes them.
            for (name, node) in folder.0.iter().filter(|(name, _)| *name != ".DS_Store") {
                match node {
                    Node::Folder(_) => {}
                    Node::Link { target } => hasher.update(format!("L {prefix}{name}\0{target}\0")),
                    Node::File {
                        hash, executable, ..
                    } => {
                        hasher.update(format!(
                            "F {prefix}{name}\0{}\0{hash}\0",
                            u8::from(*executable)
                        ));
                    }
                }
            }
            for (name, node) in &folder.0 {
                if let Node::Folder(inner) = node {
                    let path = format!("{prefix}{name}");
                    sign(inner, &path, &format!("{path}/"), hasher);
                }
            }
        }
        let mut hasher = Sha256::new();
        sign(self, ".", "", &mut hasher);
        TreeSignature(Hash::finish(hasher))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> RelativePath {
        RelativePath::new(text).unwrap()
    }

    fn file(contents: &str, executable: bool) -> Node {
        let hash = Hash::finish(Sha256::new_with_prefix(contents));
        Node::File {
            hash,
            size: contents.len() as u64,
            executable,
        }
    }

    #[test]
    fn a_signature_is_the_one_of_tree_sig_py() {
        let mut folder = Folder::default();
        for (at, node) in [
            ("b/inner/file", file("three", false)),
            ("b.txt", file("one", false)),
            ("b/run", file("two", true)),
            (
                "a-link",
                Node::Link {
                    target: "b/inner".to_owned(),
                },
            ),
            ("B2/ヒラギノ.ttc", file("", false)),
            ("B2/\u{10000}", file("four", false)),
            ("B2/\u{fb00}", file("five", false)),
            (".DS_Store", file("left out", false)),
        ] {
            folder.insert(&path(at), node).unwrap();
        }
        // The output of tree-sig.py for the same files.
        assert_eq!(
            folder.signature().to_string(),
            "cf3be7a6e2b8e4197010ed71719b2bb3f768d730db9d04d48553cec953ce89c6"
        );
    }

    #[test]
    fn a_path_is_taken_once() {
        let mut folder = Folder::default();
        folder.insert(&path("a/b"), file("", false)).unwrap();
        folder
            .insert(
                &path("a/link"),
                Node::Link {
                    target: "b".to_owned(),
                },
            )
            .unwrap();
        for at in ["a/b", "a", "a/b/c", "a/link/c"] {
            assert_eq!(
                folder.insert(&path(at), file("", false)),
                Err(Taken),
                "{at}"
            );
        }
        assert!(folder.get(&path("a/link")).is_some());
        assert!(folder.get(&path("a/link/c")).is_none());
        assert!(folder.get(&path("c")).is_none());
    }

    #[test]
    fn a_hash_is_64_digits() {
        let text = "00ff".repeat(16);
        assert_eq!(Hash::from_hex(&text).unwrap().to_string(), text);
        for bad in ["", "00", &"0g".repeat(32), &"0F".repeat(32)] {
            assert_eq!(Hash::from_hex(bad), None);
        }
    }
}
