//! The requests about the order of windows.

use sugarplum_models::{OrderMode, WindowId};
use sugarplum_skylight_protocol_base::message::MigError;

use crate::_generated::doc;

pub use crate::_generated::ordering::requests::*;

#[doc = doc!(OrderWindowList)]
/// `meta/tests/stub_errors.rs` has a request for each error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderWindowList {
    /// The windows, in the order in which they are placed. One that was decoded has at least one.
    pub windows: Vec<WindowOrder>,
}

/// Where one window of an [`OrderWindowList`] goes. The fields are those of an [`OrderWindow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowOrder {
    /// The window.
    pub window: WindowId,
    /// In or out, and where.
    pub mode: OrderMode,
    /// The window that it is placed against, or 0 for none.
    pub against: WindowId,
}

/// The checks of the stub after those of the message, with a status that no codec gives: there is a window, and the three lists
/// have the same length (else status 1000).
impl TryFrom<OrderWindowListWire> for OrderWindowList {
    type Error = MigError;

    fn try_from(wire: OrderWindowListWire) -> Result<Self, MigError> {
        let OrderWindowListWire {
            windows,
            modes,
            against,
        } = wire;
        if windows.is_empty() || modes.len() != windows.len() || against.len() != windows.len() {
            return Err(MigError::CgFailure);
        }
        let windows = windows.into_iter().zip(modes).zip(against);
        let windows = windows.map(|((window, mode), against)| WindowOrder {
            window,
            mode,
            against,
        });
        Ok(Self {
            windows: windows.collect(),
        })
    }
}

impl From<&OrderWindowList> for OrderWindowListWire {
    fn from(request: &OrderWindowList) -> Self {
        let OrderWindowList { windows } = request;
        Self {
            windows: windows.iter().map(|order| order.window).collect(),
            modes: windows.iter().map(|order| order.mode).collect(),
            against: windows.iter().map(|order| order.against).collect(),
        }
    }
}
