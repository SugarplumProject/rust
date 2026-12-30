//! Show and hide requests between processes.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::show_hide::*;
pub use replies::*;
pub use requests::*;

wire!(newtype Field: ServiceRequestId);
