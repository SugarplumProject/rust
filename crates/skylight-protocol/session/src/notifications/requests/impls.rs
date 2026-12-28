//! What `SetNotifications` does to a connection's notification bits.

use super::SetNotifications;
use crate::ProcessNotificationMask;

impl SetNotifications {
    /// The word that our server starts every connection with. Big Sur takes it from
    /// [`CreateApplication`](crate::CreateApplication), where the recordings have 0x10.
    pub const INITIAL: ProcessNotificationMask = ProcessNotificationMask::from_bits_retain(0x10);

    /// The connection's word after this request, as the stub computes it.
    #[must_use]
    pub const fn apply(&self, old: ProcessNotificationMask) -> ProcessNotificationMask {
        let (set, clear) = (self.set.bits(), self.clear.bits());
        ProcessNotificationMask::from_bits_retain(
            (set & 0x24_d01e) | ((!clear | 0xffdb_2fe1) & old.bits()),
        )
    }
}
