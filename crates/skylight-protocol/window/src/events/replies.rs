//! The replies to the requests about the events of a window.

use euclid::Length;
use sugarplum_models::{ConnectionId, WindowId, WindowPoint};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, PropertyList, Value};

pub use crate::_generated::events::replies::*;

/// A window under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundWindow {
    /// The window.
    pub window: WindowId,
    /// The connection that owns it, or 0.
    pub owner: ConnectionId,
    /// The point in the window's coordinates.
    pub point: WindowPoint,
}

/// The reply plist of [`WindowRoutingRecordsForScreenLocation`](crate::WindowRoutingRecordsForScreenLocation): the window
/// and one record of who gets the event, its owner with the point in the window's coordinates. The server puts more records
/// before that one for the parts of a window that another process draws, which no recording has; `Context ID` is 0 for the
/// owner's.
#[must_use]
pub fn routing_records(found: &FoundWindow) -> PropertyList {
    let dictionary = |entries: Vec<(&str, Value)>| -> Value {
        Value::from(entries.into_iter().collect::<Dictionary>())
    };
    let location = dictionary(vec![
        ("X", Value::from(f64::from(found.point.x))),
        ("Y", Value::from(f64::from(found.point.y))),
    ]);
    let owner = dictionary(vec![
        ("Location", location),
        ("Context ID", Value::from(0_u32)),
        ("Connection ID", Value::from(found.owner.0)),
    ]);
    PropertyList::write(&dictionary(vec![
        ("Routing Records", Value::from(vec![owner])),
        ("WindowID", Value::from(found.window.0)),
    ]))
}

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
