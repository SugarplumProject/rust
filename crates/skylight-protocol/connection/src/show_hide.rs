//! Show and hide requests between processes.

use sugarplum_models::ShowHideOperation;
use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::show_hide::{replies::*, requests::*, *};

wire!(newtype Field: ServiceRequestId);

impl ServiceRequestId {
    /// The id of the request that is taken as the `count`th of all. Its lowest bit says whether the request is one to hide.
    #[must_use]
    pub fn new(count: u32, operation: ShowHideOperation) -> Self {
        let hides = u32::from(operation == ShowHideOperation::HIDE);
        Self(count.wrapping_mul(4) | hides)
    }

    /// Whether the request is one to hide.
    #[must_use]
    pub const fn hides(self) -> bool {
        self.0 & 1 != 0
    }
}
