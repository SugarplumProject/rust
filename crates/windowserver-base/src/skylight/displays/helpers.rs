//! What the routines about the displays use to answer.

use std::time::Duration;

use sugarplum_models::{DisplayId, HostTime, ReturnCode};
use sugarplum_skylight_protocol::displays::display_state::DisplayRecord;
use sugarplum_skylight_protocol::shmem::RefreshTiming;

use crate::skylight::displays::system_state;
use crate::{Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// What `GetDisplaySystemState` says of a display, or `None` if there is no such one.
    pub(super) fn display_record(&mut self, id: DisplayId) -> Option<DisplayRecord> {
        let config = self.display();
        let seeds = self.display_description.seeds(config);
        let displays = system_state(config, seeds).displays;
        displays.into_iter().find(|display| display.id == id)
    }
}

/// The status for a display that does not exist, which is the one that the routines about a display's Spaces have for it.
/// Which one Apple's server has is not known.
pub(super) const UNKNOWN_DISPLAY: ReturnCode = ReturnCode::CG_ILLEGAL_ARGUMENT;

/// The timing that Apple's server gave in every recorded reply, on a virtual Mac without a GPU: 30 times a second, and no last
/// refresh. The display's real one is not known here yet.
pub(in crate::skylight) const REFRESH_TIMING: RefreshTiming = RefreshTiming {
    last_refresh: HostTime::from_nanos(0),
    interval: Duration::from_nanos(33_333_333),
};
