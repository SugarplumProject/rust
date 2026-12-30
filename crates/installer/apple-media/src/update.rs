//! What [`extract`](crate::extract()) needs of an installer, and no more, so that it does not matter how one is read.

use crate::error::Result;
use crate::release::MacOsVersion;

/// The software update in an installer. It has the files of the system in several payloads, which can be read at the same time.
pub trait SoftwareUpdate: Sync {
    /// The version of macOS that it installs.
    fn version(&self) -> &MacOsVersion;

    /// How many bytes each payload has in the installer.
    fn payload_sizes(&self) -> Vec<u64>;

    /// Hands every entry of a payload to `visit`, in order. `progress` is told of bytes of the payload that are done, which add up to
    /// its size. An error of either ends the reading and is returned.
    ///
    /// # Errors
    ///
    /// What is wrong with the installer, or the error of `progress` or `visit`.
    fn read_payload(
        &self,
        payload: usize,
        progress: &mut dyn FnMut(u64) -> Result<()>,
        visit: &mut dyn FnMut(Entry<'_>, &mut dyn Contents) -> Result<()>,
    ) -> Result<()>;
}

/// An entry of a payload. Nothing about it was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Its path in macOS, without a `/` in front. That of the top folder is empty.
    pub path: &'a str,
    /// What it is.
    pub kind: EntryKind<'a>,
}

/// What an [`Entry`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind<'a> {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A symbolic link.
    Link {
        /// What it leads to.
        target: &'a str,
    },
    /// Something else, such as a device.
    Other,
}

/// The contents of an entry. Those that nobody reads are skipped.
pub trait Contents {
    /// Hands them to `take`, in parts of a few megabytes at most.
    ///
    /// # Errors
    ///
    /// What is wrong with the installer, or the error of `take`.
    fn read(&mut self, take: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>;
}
