//! Show and hide requests between processes.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/ServiceRequestId.txt"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceRequestId(pub u32);

wire!(newtype Field: ServiceRequestId);
