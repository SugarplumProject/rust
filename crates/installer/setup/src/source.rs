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

    pub(crate) const fn is_development(&self) -> bool {
        matches!(self, Self::Folder(_))
    }
}
