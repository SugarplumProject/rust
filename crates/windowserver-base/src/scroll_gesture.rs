//! The gesture of scrolling that is under way, and who has to be told how it goes on.

use sugarplum_models::ConnectionId;

use crate::Scroll;
use crate::input::ScrollReceivers;

/// The gesture that began and has not ended, if there is one.
#[derive(Debug, Default)]
pub(crate) struct ScrollGesture {
    running: Option<Running>,
}

#[derive(Debug)]
struct Running {
    /// The first scroll.
    began: Scroll,
    /// Who was told that it began.
    receivers: ScrollReceivers,
}

impl ScrollGesture {
    /// A gesture begins with this scroll, which these are told of.
    pub fn begin(&mut self, began: Scroll, receivers: ScrollReceivers) {
        self.running = Some(Running { began, receivers });
    }

    /// Who gets what is part of the gesture. Without one, that is nobody.
    pub fn receivers(&self) -> ScrollReceivers {
        self.running
            .as_ref()
            .map(|gesture| gesture.receivers.clone())
            .unwrap_or_default()
    }

    /// End the gesture. Returns who is to be told.
    pub fn take(&mut self) -> ScrollReceivers {
        self.running
            .take()
            .map(|gesture| gesture.receivers)
            .unwrap_or_default()
    }

    /// The scroll that would end the gesture, if there is one.
    pub fn end(&self) -> Option<Scroll> {
        self.running.as_ref().map(|gesture| gesture.began.end())
    }

    /// A connection closed, so nobody has to be told there that the gesture ends.
    pub fn forget_connection(&mut self, client: ConnectionId) {
        if let Some(gesture) = &mut self.running {
            let ScrollReceivers { target, background } = &mut gesture.receivers;
            *target = target.filter(|&(_, owner)| owner != client);
            background.retain(|&other| other != client);
        }
    }
}
