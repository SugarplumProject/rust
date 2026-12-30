//! Show and hide requests between processes.

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::show_hide::{replies::*, requests::*, *};

wire!(newtype Field: ServiceRequestId);
