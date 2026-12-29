//! The routines about Spaces and managed displays that Apple's SkyLight asks around windows and menus, and
//! `CopyWindowsWithOptionsAndTags`, which lists the windows of Spaces.
//!
//! Layouts are from the disassembly of the server stubs in SkyLight 20G1443 and agree with the Big Sur recordings. A
//! managed display is named by its UUID; all ones ([`DisplayUuid::MAIN`](sugarplum_models::DisplayUuid::MAIN)) is the main
//! display.

#![forbid(unsafe_code)]

mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated.rs"));
}
mod replies;
mod requests;

use sugarplum_models::{Pid, SpaceType};
use sugarplum_skylight_protocol_base::{newtype, wire};

pub use generated::*;
pub use replies::*;
pub use requests::*;

include!(concat!(env!("OUT_DIR"), "/generated/WindowListOptions.rs"));

/// The bits that have no name in the definitions. The names are ours.
impl WindowListOptions {
    /// Adds one more kind of window that is not ordered in, which is not understood.
    pub const UNDECODED_ORDERED_OUT: Self = Self::from_bits_retain(1 << 2);
    /// Only list windows the connection holds a first kind of right on. A connection holds every right on its own
    /// windows and none on others, unless it was given one.
    pub const RIGHT_40: Self = Self::from_bits_retain(1 << 6);
    /// Only list windows the connection holds a second kind of right on.
    pub const RIGHT_80: Self = Self::from_bits_retain(1 << 7);
    /// Only list windows the connection holds a third kind of right on.
    pub const RIGHT_100: Self = Self::from_bits_retain(1 << 8);
    /// Windows with tag bit 49 are listed whatever connection owns them.
    pub const TAG_49_OF_ANYONE: Self = Self::from_bits_retain(1 << 31);
    /// The three rights.
    pub const RIGHTS: Self = Self::RIGHT_40.union(Self::RIGHT_80).union(Self::RIGHT_100);
}

wire!(bitflags Field: WindowListOptions);

include!(concat!(env!("OUT_DIR"), "/generated/SpaceCreateOptions.rs"));

wire!(bitflags Field: SpaceCreateOptions);

include!(concat!(
    env!("OUT_DIR"),
    "/generated/SpaceManagementMode.rs"
));

wire!(newtype u64: SpaceManagementMode);

/// The Space a [`SpaceCreate`] asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSpace {
    /// Its type (`type`).
    pub kind: SpaceType,
    /// What the client calls it (`uuid`), or empty: a plain name such as `dock` in every sample, and no UUID.
    pub identifier: String,
    /// The processes it is for (`pid`): Notification Center names its own, and Dock none.
    pub pids: Vec<Pid>,
}

#[cfg(test)]
mod tests;
