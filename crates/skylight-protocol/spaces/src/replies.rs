//! The replies to the requests about Spaces and managed displays.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod helpers;
mod impls;

use sugarplum_models::{SpaceId, SpaceType, SpaceUuid};

pub use generated::*;
pub use helpers::*;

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
