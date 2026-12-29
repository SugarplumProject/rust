//! Show and hide requests between processes.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::{newtype, wire};

pub use replies::*;
pub use requests::*;

include!(concat!(env!("OUT_DIR"), "/generated/ServiceRequestId.rs"));

wire!(newtype Field: ServiceRequestId);
