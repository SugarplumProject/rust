//! The event taps of the session, which clients place to see the events of all apps.

use sugarplum_models::{ConnectionId, EventMask, Pid};
use sugarplum_skylight_protocol::session::{
    EventTapId, EventTapLocation, EventTapPlacement, EventTapPriority, PlaceTap,
};

use crate::limits::MAX_EVENT_TAPS_PER_PROCESS;

/// One event tap. It only listens: the server accepts no other kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventTap {
    /// Its number.
    pub id: EventTapId,
    /// The socket that the request for it came on. Clients send it on the session port, so that is the relay's control socket
    /// and not the connection of the process.
    pub socket: ConnectionId,
    /// The process that placed it.
    pub pid: Pid,
    /// Where it gets the events.
    pub location: EventTapLocation,
    /// Its priority among the taps there.
    pub priority: EventTapPriority,
    /// The events it asked for and may see.
    pub mask: EventMask,
    /// Whether it is switched on.
    pub enabled: bool,
}

/// The event taps. Nothing sends them events yet.
#[derive(Debug)]
pub(crate) struct EventTaps {
    /// Those with the same location are in the order in which an event reaches them.
    taps: Vec<EventTap>,
    /// The number given to a tap last. They are counted across the session.
    last_id: EventTapId,
}

impl Default for EventTaps {
    fn default() -> Self {
        Self {
            taps: Vec::new(),
            // The first tap is number 1.
            last_id: EventTapId(0),
        }
    }
}

impl EventTaps {
    /// Add the tap that a process asks for, which is on from the start. Returns its number, or `None` if the process has too
    /// many.
    pub fn place(
        &mut self,
        socket: ConnectionId,
        pid: Pid,
        request: &PlaceTap,
    ) -> Option<EventTapId> {
        let held = self.taps.iter().filter(|tap| tap.pid == pid).count();
        if held >= MAX_EVENT_TAPS_PER_PROCESS {
            return None;
        }
        let id = self.next_id();
        let &PlaceTap {
            location,
            priority,
            placement,
            events: mask,
            ..
        } = request;
        let comes_before = |tap: &EventTap| {
            let first = placement == EventTapPlacement::HEAD && priority == tap.priority;
            tap.location == location && (priority > tap.priority || first)
        };
        let at = self.taps.iter().position(comes_before);
        let tap = EventTap {
            id,
            socket,
            pid,
            location,
            priority,
            mask,
            enabled: true,
        };
        self.taps.insert(at.unwrap_or(self.taps.len()), tap);
        Some(id)
    }

    /// A number that no tap has. It is never [`EventTapId::ALL`].
    fn next_id(&mut self) -> EventTapId {
        loop {
            let id = EventTapId(self.last_id.0.wrapping_add(1));
            self.last_id = id;
            if id != EventTapId::ALL && self.get(id).is_none() {
                return id;
            }
        }
    }

    /// The tap with this number.
    pub fn get(&self, id: EventTapId) -> Option<&EventTap> {
        self.taps.iter().find(|tap| tap.id == id)
    }

    /// Every tap. Those with the same location are in the order in which an event reaches them.
    pub fn iter(&self) -> impl Iterator<Item = &EventTap> {
        self.taps.iter()
    }

    /// Switch a tap on or off, or every tap for [`EventTapId::ALL`]. `false` if there is no such tap.
    pub fn set_enabled(&mut self, id: EventTapId, enabled: bool) -> bool {
        let mut found = id == EventTapId::ALL;
        for tap in &mut self.taps {
            if id == EventTapId::ALL || tap.id == id {
                tap.enabled = enabled;
                found = true;
            }
        }
        found
    }

    /// Remove a tap. `false` if there is no such tap.
    pub fn release(&mut self, id: EventTapId) -> bool {
        let before = self.taps.len();
        self.taps.retain(|tap| tap.id != id);
        self.taps.len() < before
    }

    /// Remove the taps of a process that has no connection left.
    pub fn forget_process(&mut self, pid: Pid) {
        self.taps.retain(|tap| tap.pid != pid);
    }

    /// Remove the taps that were asked for on a socket which closed.
    pub fn forget_connection(&mut self, client: ConnectionId) {
        self.taps.retain(|tap| tap.socket != client);
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::PortHandle;
    use sugarplum_skylight_protocol::session::EventTapOptions;

    use super::*;

    const SOCKET: ConnectionId = ConnectionId(1);
    const PID: Pid = Pid(10);

    const fn request(
        location: EventTapLocation,
        priority: EventTapPriority,
        placement: EventTapPlacement,
    ) -> PlaceTap {
        PlaceTap {
            tap: PortHandle(1),
            location,
            priority,
            placement,
            options: EventTapOptions::LISTEN_ONLY,
            events: EventMask::MOUSE_MOVED,
        }
    }

    #[test]
    fn taps_are_ordered_by_priority_and_then_by_placement() {
        use EventTapPlacement as Place;
        let mut taps = EventTaps::default();
        let mut place = |location, priority, placement| {
            let priority = EventTapPriority(priority);
            taps.place(SOCKET, PID, &request(location, priority, placement))
                .unwrap()
        };
        let session = EventTapLocation::SESSION;
        let low = place(session, 0, Place::HEAD);
        let last = place(session, 0, Place::TAIL);
        let other = place(EventTapLocation::HID, 3, Place::HEAD);
        let first_low = place(session, 0, Place::HEAD);
        let high = place(session, 2, Place::TAIL);
        // Any number but that of the head is the tail.
        let second_high = place(session, 2, EventTapPlacement(7));
        let of = |location| -> Vec<_> {
            let there = taps.iter().filter(|tap| tap.location == location);
            there.map(|tap| tap.id).collect()
        };
        assert_eq!(of(session), [high, second_high, first_low, low, last]);
        assert_eq!(of(EventTapLocation::HID), [other]);
    }

    #[test]
    fn a_number_is_neither_zero_nor_that_of_another_tap() {
        let mut taps = EventTaps::default();
        let session = EventTapLocation::SESSION;
        let request = request(session, EventTapPriority(0), EventTapPlacement::TAIL);
        let place = |taps: &mut EventTaps| taps.place(SOCKET, PID, &request).unwrap();
        assert_eq!(place(&mut taps), EventTapId(1));
        taps.last_id = EventTapId(u32::MAX - 1);
        assert_eq!(place(&mut taps), EventTapId(u32::MAX));
        assert_eq!(place(&mut taps), EventTapId(2));
    }
}
