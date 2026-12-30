//! Where a window is on the desktop, and what it is placed by and with.

mod replies;

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::placement::{requests::*, *};
pub use replies::*;

wire!(bitflags u64: SnapEdges);

#[cfg(test)]
mod tests;
