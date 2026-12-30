//! Apple's files for Sugarplum, read straight out of the user's own macOS installer.
//!
//! Nothing is mounted, no other program runs, nothing needs root, and the installer is not copied. The files are a few layers down.
//! Each layer is read through the one below, at any position and by several threads:
//!
//! 1. A USB stick or an image that `createinstallmedia` made has a partition map with an HFS+ volume (`partitions` and `hfs`). In
//!    the installer app on it is `SharedSupport.dmg`.
//! 2. `SharedSupport.dmg` is a disk image (`disk_image`) with an HFS+ volume of its own. `InstallAssistant.pkg` ends with that image
//!    and its trailer, so it reads as one without unpacking it.
//! 3. That volume has the software update as a zip file, with the system in `AssetData/payloadv2/payload.NNN`.
//! 4. Each payload is an Apple Archive with a part of the system's files, in chunks that are compressed on their own (`payload`).
//!
//! [`Installer::open`] finds the update in any of these, and [`extract()`] writes the files that a [`Release`] names into a new
//! folder and compares them with the hashes that it has. [`verify()`] compares files that are there already. [`BIG_SUR`] is the release
//! that Sugarplum runs on.
//!
//! The installer is not trusted. A damaged or hostile one is an [`Error`]: no length in it is allocated without a limit, and no path
//! or link in it leads out of the output folder.
//!
//! [`DsmosKey`] is the key for Apple's encrypted programs, which the user has to have. The crate can check one, but has none.

#![forbid(unsafe_code)]

mod disk_image;
mod dsmos;
mod error;
mod extract;
mod hfs;
mod installer;
mod macho;
mod partitions;
mod path;
mod payload;
mod release;
mod source;
mod tree;
mod update;
mod verify;

pub use dsmos::{DsmosKey, KeyError};
pub use error::{Difference, Error, Mismatch, Property, Result};
pub use extract::{Extracted, Options, Phase, Progress, extract};
pub use installer::Installer;
pub use macho::DependencyChange;
pub use release::{BIG_SUR, Layout, MacOsVersion, Pin, Release, Rule, Tree};
pub use source::ReadAt;
pub use tree::{Hash, TreeSignature};
pub use update::{Contents, Entry, EntryKind, SoftwareUpdate};
pub use verify::verify;
