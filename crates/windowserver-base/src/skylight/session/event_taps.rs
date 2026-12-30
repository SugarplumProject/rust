//! Event taps: clients place them, but no events are sent to them yet (`SugarplumProject/sugarplum#159`).

use sugarplum_models::{EventMask, ReturnCode};
use sugarplum_skylight_protocol::fields::WideBool;
use sugarplum_skylight_protocol::session::{
    EnableEventTap, EventTapIsEnabled, EventTapIsEnabledReply, EventTapOptions, PlaceTap,
    PlaceTapReply, ReleaseEventTap,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;

/// Kept until the process has no connection left, and nothing is sent to it yet (`SugarplumProject/sugarplum#159`).
///
/// On Big Sur a client needs a right for a tap that changes events, and another one, Input Monitoring, to see the keys that are
/// pressed. No client has either here.
///
/// The port is not kept: the request comes on the session port, so the relay gives the port up when the request is answered,
/// refused or not. Sending events needs a port that lasts.
impl Handler for PlaceTap {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if !self.location.is_known() {
            return Err(Reason::NoTapLocation(self.location).with(ReturnCode::CG_RANGE_CHECK));
        }
        if !self.options.contains(EventTapOptions::LISTEN_ONLY) {
            return Err(Reason::ChangingTap.with(ReturnCode::CG_INVALID_CONNECTION));
        }
        let keys = EventMask::KEY_DOWN | EventMask::KEY_UP;
        let events = self.events - keys;
        if events.is_empty() && self.events.intersects(keys) {
            return Err(Reason::KeyTap.with(ReturnCode::CG_RANGE_CHECK));
        }
        let granted = Self { events, ..self };
        let Some(id) = cx.server.event_taps.place(cx.client, cx.pid, &granted) else {
            return Err(Reason::EventTapLimit.with(ReturnCode::CG_FAILURE));
        };
        tracing::info!(
            pid = cx.pid.0,
            tap = id.0,
            location = self.location.0,
            mask = %format_args!("{:#x}", events.bits()),
            "event tap placed, which no events are sent to yet"
        );
        Ok(PlaceTapReply { id, events })
    }
}

/// Any client may release any tap, as on Big Sur. There every tap with the same port goes with it. Here only the tap itself
/// does, because the server cannot tell whether two taps have the same port. `CGEventTapCreate` makes a port for each.
impl Handler for ReleaseEventTap {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if !cx.server.event_taps.release(self.tap) {
            return Err(Reason::NoEventTap(self.tap).with(ReturnCode::CG_RANGE_CHECK));
        }
        Ok(())
    }
}

/// Any client may switch any tap, as on Big Sur. It has no effect until events are sent to taps.
impl Handler for EnableEventTap {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if !cx.server.event_taps.set_enabled(self.tap, self.enable.0) {
            return Err(Reason::NoEventTap(self.tap).with(ReturnCode::CG_RANGE_CHECK));
        }
        Ok(())
    }
}

/// As [`EnableEventTap`] left it.
impl Handler for EventTapIsEnabled {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        match cx.server.event_taps.get(self.tap) {
            Some(tap) => Ok(EventTapIsEnabledReply {
                enabled: WideBool(tap.enabled),
            }),
            None => Err(Reason::NoEventTap(self.tap).with(ReturnCode::CG_RANGE_CHECK)),
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ConnectionId, Pid, PortHandle, PortKind};
    use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
    use sugarplum_skylight_protocol::session::{
        EventTapId, EventTapLocation, EventTapPlacement, EventTapPriority,
    };

    use super::*;
    use crate::limits::MAX_EVENT_TAPS_PER_PROCESS;
    use crate::skylight::request::tests::{
        NoPixels, ask, call, new_client, retcode, sender, server,
    };
    use crate::{EventTap, WindowServer};

    const PID: u32 = 30;

    /// What FinderKit asks for in a save or open panel.
    const FLAGS_CHANGED: PlaceTap = PlaceTap {
        tap: PortHandle(5),
        location: EventTapLocation::SESSION,
        priority: EventTapPriority(0),
        placement: EventTapPlacement::HEAD,
        options: EventTapOptions::LISTEN_ONLY,
        events: EventMask::from_bits_retain(0x1000),
    };

    /// Place a tap for a process, through the relay's control socket. Returns its number and the events it gets.
    fn place(
        server: &mut WindowServer<NoPixels>,
        relay: ConnectionId,
        pid: u32,
        request: &PlaceTap,
    ) -> Result<(EventTapId, u32), i32> {
        let reply = ask(server, relay, sender(pid, 2), request);
        if retcode(&reply) != 0 {
            assert_eq!(reply.len(), 36);
            return Err(retcode(&reply));
        }
        assert_eq!(reply.len(), 44);
        let word = |at: usize| u32::from_le_bytes(reply[at..at + 4].try_into().unwrap());
        Ok((EventTapId(word(36)), word(40)))
    }

    #[test]
    fn a_tap_is_placed_with_the_events_that_its_client_may_see() {
        let mut server = server();
        let relay = server.connect(None).unwrap();
        let (id, mask) = place(&mut server, relay, PID, &FLAGS_CHANGED).unwrap();
        assert_ne!(id, EventTapId::ALL);
        assert_eq!(mask, 0x1000);
        let tap = EventTap {
            id,
            socket: relay,
            pid: Pid(PID),
            location: EventTapLocation::SESSION,
            priority: EventTapPriority(0),
            mask: FLAGS_CHANGED.events,
            enabled: true,
        };
        assert_eq!(server.event_taps().collect::<Vec<_>>(), [&tap]);

        let mut granted = |mask| {
            let request = PlaceTap {
                events: EventMask::from_bits_retain(mask),
                ..FLAGS_CHANGED
            };
            place(&mut server, relay, PID, &request).map(|tap| tap.1)
        };
        assert_eq!(granted(0xffff_ffff), Ok(0xffff_f3ff));
        assert_eq!(granted(0x1c00), Ok(0x1000));
        assert_eq!(granted(0), Ok(0));
        for keys in [0x400, 0x800, 0xc00] {
            assert_eq!(granted(keys), Err(1007), "{keys:#x}");
        }
        assert_eq!(server.event_taps().count(), 4);
    }

    #[test]
    fn a_tap_at_no_location_or_that_changes_events_is_refused() {
        let mut server = server();
        let relay = server.connect(None).unwrap();
        let nowhere = PlaceTap {
            location: EventTapLocation(3),
            ..FLAGS_CHANGED
        };
        let changing = PlaceTap {
            options: EventTapOptions::empty(),
            ..FLAGS_CHANGED
        };
        // The location is looked at first.
        let both = PlaceTap {
            options: EventTapOptions::empty(),
            ..nowhere
        };
        for (request, code) in [(nowhere, 1007), (changing, 1002), (both, 1007)] {
            assert_eq!(place(&mut server, relay, PID, &request), Err(code));
        }
        assert_eq!(server.event_taps().count(), 0);
    }

    #[test]
    fn a_tap_is_switched_asked_about_and_released_by_its_number() {
        let mut server = server();
        let relay = server.connect(None).unwrap();
        let mut new = || place(&mut server, relay, PID, &FLAGS_CHANGED).unwrap().0;
        let [first, second] = [new(), new()];
        // Another process may too.
        let who = sender(PID + 1, 3);
        let enabled = |server: &mut WindowServer<NoPixels>, id| {
            let reply = ask(server, relay, who, &EventTapIsEnabled { tap: id });
            let value = reply.get(36) == Some(&1);
            if retcode(&reply) == 0 {
                let enabled = WideBool(value);
                assert_eq!(reply, EventTapIsEnabledReply { enabled }.encode());
            }
            (retcode(&reply), value)
        };
        let enable = |server: &mut WindowServer<NoPixels>, id, on| {
            let enable = WideBool(false);
            let mut payload = EnableEventTap { tap: id, enable }.encode();
            payload[36..].copy_from_slice(&u32::to_le_bytes(on));
            retcode(&call(server, relay, who, PortKind::Session, &payload))
        };
        assert_eq!(enabled(&mut server, first), (0, true));
        assert_eq!(enable(&mut server, first, 0), 0);
        assert_eq!(enabled(&mut server, first), (0, false));
        assert_eq!(enabled(&mut server, second), (0, true));
        // Anything but 0 is on, also a word whose low byte is 0.
        assert_eq!(enable(&mut server, first, 0x100), 0);
        assert_eq!(enabled(&mut server, first), (0, true));
        for on in [0, 1] {
            assert_eq!(enable(&mut server, EventTapId::ALL, on), 0);
            for id in [first, second] {
                assert_eq!(enabled(&mut server, id), (0, on == 1));
            }
        }

        let release = |server: &mut WindowServer<NoPixels>, id| {
            retcode(&ask(server, relay, who, &ReleaseEventTap { tap: id }))
        };
        assert_eq!(release(&mut server, first), 0);
        assert_eq!(release(&mut server, first), 1007);
        assert_eq!(release(&mut server, EventTapId::ALL), 1007);
        assert_eq!(enable(&mut server, first, 1), 1007);
        assert_eq!(enabled(&mut server, first), (1007, false));
        assert_eq!(enabled(&mut server, second), (0, true));
    }

    #[test]
    fn a_process_has_a_bounded_number_of_taps_until_its_last_connection_closes() {
        let mut server = server();
        let relay = server.connect(None).unwrap();
        let connections = [(); 2].map(|()| new_client(&mut server, PID));
        for _ in 0..MAX_EVENT_TAPS_PER_PROCESS {
            assert!(place(&mut server, relay, PID, &FLAGS_CHANGED).is_ok());
        }
        let one_more = place(&mut server, relay, PID, &FLAGS_CHANGED);
        assert_eq!(one_more, Err(1000));
        let (other, _) = place(&mut server, relay, PID + 1, &FLAGS_CHANGED).unwrap();
        let [first, second] = connections;
        let _ = server.disconnect(first);
        assert_eq!(server.event_taps().count(), MAX_EVENT_TAPS_PER_PROCESS + 1);
        let _ = server.disconnect(second);
        let left: Vec<_> = server.event_taps().map(|tap| tap.id).collect();
        assert_eq!(left, [other]);
        // A relay that goes takes those of every process.
        let _ = server.disconnect(relay);
        assert_eq!(server.event_taps().count(), 0);
    }
}
