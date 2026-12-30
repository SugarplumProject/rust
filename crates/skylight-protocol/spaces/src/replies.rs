//! The replies to the requests about Spaces and managed displays.

mod helpers;
mod impls;

use sugarplum_models::{SpaceId, SpaceType, SpaceUuid};

pub use crate::_generated::replies::*;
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
