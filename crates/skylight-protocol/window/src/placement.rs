//! Where a window is on the desktop, and what it is placed by and with.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::placement::*;
pub use replies::*;
pub use requests::*;

wire!(bitflags u64: SnapEdges);

#[cfg(test)]
mod tests;
