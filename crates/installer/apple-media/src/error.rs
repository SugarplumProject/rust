//! What can go wrong.

use std::borrow::Cow;
use std::io;
use std::path::PathBuf;

use derive_more::Display;
use uuid::Uuid;

use crate::release::MacOsVersion;
use crate::tree::{Hash, TreeSignature};

/// The result of what reads an installer.
pub type Result<T> = std::result::Result<T, Error>;

/// Why an installer could not be read, or its files not be written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The installer could not be read.
    #[error("could not read the installer")]
    Read(#[source] io::Error),
    /// An unpacked file or folder could not be read.
    #[error("could not read {}", path.display())]
    ReadBack {
        /// Which one.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// A file or folder could not be written.
    #[error("could not write {}", path.display())]
    Write {
        /// Which one.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The file is none of the kinds of installers that this crate reads.
    #[error("this is no macOS installer that can be read: {0}")]
    NotAnInstaller(Cow<'static, str>),
    /// A part of the installer breaks the rules of its format, for example because the download was not finished.
    #[error("the installer is damaged: {part}: {problem}")]
    Damaged {
        /// Which part, as in "the disk image".
        part: &'static str,
        /// What is wrong with it.
        problem: Cow<'static, str>,
    },
    /// A part of the installer uses something of its format that Apple's installers don't.
    #[error("{part} has {feature}, which is not supported")]
    Unsupported {
        /// Which part.
        part: &'static str,
        /// What it uses.
        feature: Cow<'static, str>,
    },
    /// The installer is for another version of macOS.
    #[error("this installer has macOS {found}, but Sugarplum needs {needed}")]
    WrongRelease {
        /// The version that the installer has.
        found: MacOsVersion,
        /// The version that it has to have.
        needed: MacOsVersion,
    },
    /// Files that the release has to have are not in the installer.
    #[error("the installer lacks {}", .0.join(", "))]
    Missing(Vec<String>),
    /// Unpacked files are not what Apple shipped.
    #[error("the unpacked files differ from Apple's: {}", list(.0))]
    Mismatch(Vec<Mismatch>),
    /// The output folder, or the one that it is made in, is there already.
    #[error("{} already exists", .0.display())]
    OutputExists(PathBuf),
    /// This program could not cope with the installer. It should have said what is wrong with it.
    #[error("this program has a bug that the installer brings out: {0}")]
    Bug(String),
    /// The caller asked to stop.
    #[error("cancelled")]
    Cancelled,
}

impl Error {
    /// What an I/O error of reading `part` means. Bytes that are not there, or that a crate can't make sense of, are damage.
    pub(crate) fn reading(part: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |error| match error.kind() {
            io::ErrorKind::UnexpectedEof => Self::damaged(part, "it is cut off"),
            io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => {
                Self::damaged(part, error.to_string())
            }
            _ => Self::Read(error),
        }
    }

    pub(crate) fn damaged(part: &'static str, problem: impl Into<Cow<'static, str>>) -> Self {
        Self::Damaged {
            part,
            problem: problem.into(),
        }
    }

    pub(crate) fn unsupported(part: &'static str, feature: impl Into<Cow<'static, str>>) -> Self {
        Self::Unsupported {
            part,
            feature: feature.into(),
        }
    }
}

/// An unpacked file or folder that is not as in Apple's release.
#[derive(Clone, Debug, Display, PartialEq, Eq)]
#[display("{path} is {difference}")]
pub struct Mismatch {
    /// The file or folder, in the output folder.
    pub path: String,
    /// What is wrong with it.
    pub difference: Difference,
}

/// How something differs from Apple's release.
#[derive(Clone, Debug, Display, PartialEq, Eq)]
pub enum Difference {
    /// The release does not have it. Nothing of the release is wrong here.
    #[display("there instead of nothing")]
    Extra,
    /// It is not there, or is so different that this can't be read from it.
    #[display("missing instead of {_0}")]
    Missing(Property),
    /// It is of another kind, for example a link.
    #[display("something else instead of {_0}")]
    OtherKind(Property),
    /// It is the `.sig` file of a folder, and does not have its signature.
    #[display("another instead of the signature of its folder")]
    OtherSignature,
    /// It is there, but has something else in it.
    #[display("{found} instead of {expected}")]
    Changed {
        /// What the release has.
        expected: Property,
        /// What it has.
        found: Property,
    },
}

/// What a file or folder is or has, as far as a release says it.
#[derive(Clone, Copy, Debug, Display, PartialEq, Eq)]
pub enum Property {
    /// It is a folder.
    #[display("a folder")]
    Folder,
    /// It is a file.
    #[display("a file")]
    File,
    /// The signature of a folder.
    Signature(TreeSignature),
    /// The hash of a file.
    Hash(Hash),
    /// The size of a file in bytes.
    #[display("{_0} bytes")]
    Size(u64),
    /// The UUID of a dyld shared cache.
    Uuid(Uuid),
}

fn list(mismatches: &[Mismatch]) -> String {
    mismatches
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mismatch_says_what_is_wrong() {
        let size = Property::Size;
        for (difference, expected) in [
            (Difference::Extra, "a/b is there instead of nothing"),
            (
                Difference::Missing(size(7)),
                "a/b is missing instead of 7 bytes",
            ),
            (
                Difference::OtherKind(Property::File),
                "a/b is something else instead of a file",
            ),
            (
                Difference::OtherSignature,
                "a/b is another instead of the signature of its folder",
            ),
            (
                Difference::Changed {
                    expected: size(7),
                    found: size(8),
                },
                "a/b is 8 bytes instead of 7 bytes",
            ),
        ] {
            let mismatch = Mismatch {
                path: "a/b".to_owned(),
                difference,
            };
            assert_eq!(mismatch.to_string(), expected);
        }
    }
}
