//! How the replies about the events of a window are made, and what the routines' replies are made of.

use euclid::Length;
use sugarplum_models::{ConnectionId, WindowId};
use sugarplum_skylight_protocol_base::formats::plist::PropertyList;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use super::{FindWindowReply, FoundWindow};
use crate::WindowRoutingRecordsForScreenLocation;

/// Without a window it is window 0 of connection 0, and no point.
impl From<Option<FoundWindow>> for FindWindowReply {
    fn from(found: Option<FoundWindow>) -> Self {
        let point = found.map(|found| found.point);
        Self {
            x: point.map(|point| Length::new(point.x)),
            y: point.map(|point| Length::new(point.y)),
            window: found.map_or(WindowId::NONE, |found| found.window),
            owner: found.map_or(ConnectionId(0), |found| found.owner),
        }
    }
}

// The count is the byte length: 165 in the recorded replies.
impl ArrayRoutine for WindowRoutingRecordsForScreenLocation {
    type Array = PropertyList;
    const BYTES_PER_COUNT: usize = 1;
}
