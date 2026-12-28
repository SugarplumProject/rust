//! The replies to the requests about Spaces and managed displays.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod helpers;
mod impls;

use sugarplum_models::{SpaceId, SpaceType, SpaceUuid};

pub use generated::*;
pub use helpers::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/SpaceCopyNameReply.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceCopyNameReply {
    /// The name. One too long for the server's buffer (0x400 bytes with the NUL) is cut where it is written.
    pub name: String,
}

/// A Space as [`managed_displays`] describes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManagedSpace {
    /// The Space.
    pub id: SpaceId,
    /// Its type.
    pub kind: SpaceType,
    /// Its UUID, which the first user Space does not have.
    pub uuid: Option<SpaceUuid>,
}
