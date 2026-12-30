//! Event taps: how a client asks to see the events of the whole session (`CGEventTapCreate`).

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::event_taps::{replies::*, requests::*, *};

impl EventTapLocation {
    /// Whether [`PlaceTap`] takes it: `cmp r15d, 0x2; jbe` in `__XPlaceTap`.
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 <= Self::ANNOTATED_SESSION.0
    }
}

wire!(newtype Field: EventTapId, EventTapLocation, EventTapPriority, EventTapPlacement);

wire!(bitflags Field: EventTapOptions);

#[cfg(test)]
mod tests {
    use sugarplum_models::{EventMask, PortHandle};
    use sugarplum_skylight_protocol_base::fields::WideBool;
    use sugarplum_skylight_protocol_base::message::{Message, encode_request};
    use sugarplum_skylight_protocol_base::routine::{Reply, ReplyMessage, RequestMessage};

    use super::*;
    use crate::tests::same_as;

    /// Requests as Big Sur's WindowServer received them in `goal27-mig-paired`, and the replies it built. The tap is FinderKit's.
    mod recorded {
        pub(super) const PLACE: [u8; 68] = [
            0x12, 0x11, 0x00, 0x80, 0x44, 0x00, 0x00, 0x00, 0x2f, 0xf1, 0x00, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x84, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x37, 0x81, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00,
        ];
        pub(super) const PLACE_REPLY: [u8; 44] = [
            0x12, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x2f, 0xf1, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xe8, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xba, 0x58, 0x1b, 0x3d, 0x00, 0x10,
            0x00, 0x00,
        ];
        pub(super) const ENABLE: [u8; 40] = [
            0x12, 0x11, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0xd3, 0xc1, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x87, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0xcd, 0x7c, 0xe8, 0x46, 0x01, 0x00, 0x00, 0x00,
        ];
        pub(super) const DISABLE: [u8; 40] = [
            0x12, 0x11, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x67, 0xc1, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x87, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0xcd, 0x7c, 0xe8, 0x46, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const ENABLE_REPLY: [u8; 36] = [
            0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xd3, 0xc1, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xeb, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const RELEASE: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x8b, 0xc6, 0x00, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x86, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0xba, 0x58, 0x1b, 0x3d,
        ];
        pub(super) const RELEASE_REPLY: [u8; 36] = [
            0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x8b, 0xc6, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xea, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
    }

    /// The handle that the relay gives the port of a tap.
    const PORT: PortHandle = PortHandle(5);

    /// Check that a recorded request is read as this one, and that this one is written as it.
    fn read_and_written<R: RequestMessage + PartialEq + std::fmt::Debug>(raw: &[u8], request: &R) {
        // The payload that the relay forwards for it.
        let payload =
            encode_request::<()>(raw, |_, _, _| Ok(PORT), |_, _, _| unreachable!()).unwrap();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(R::decode(&message).as_ref(), Ok(request));
        // The relay sets the kinds of the header's port rights itself.
        let (ours, theirs) = same_as(&request.encode(), &payload, &[]);
        assert_eq!(ours, theirs);
    }

    /// Check that a reply is the recorded one.
    fn answered<R: RequestMessage>(reply: &impl Reply<R>, recorded: &[u8]) {
        let (ours, recorded) = same_as(&reply.payload().unwrap(), recorded, &[]);
        assert_eq!(ours, recorded);
    }

    #[test]
    fn a_tap_is_placed_as_recorded() {
        let request = PlaceTap {
            tap: PORT,
            location: EventTapLocation::SESSION,
            priority: EventTapPriority(0),
            placement: EventTapPlacement::HEAD,
            options: EventTapOptions::LISTEN_ONLY,
            events: EventMask::from_bits_retain(0x1000),
        };
        read_and_written(&recorded::PLACE, &request);
        let reply = PlaceTapReply {
            id: EventTapId(0x3d1b_58ba),
            events: request.events,
        };
        answered::<PlaceTap>(&reply, &recorded::PLACE_REPLY);
    }

    #[test]
    fn every_field_of_a_tap_has_its_own_place() {
        let request = PlaceTap {
            tap: PORT,
            location: EventTapLocation(1),
            priority: EventTapPriority(2),
            placement: EventTapPlacement(3),
            options: EventTapOptions::from_bits_retain(4),
            events: EventMask::from_bits_retain(5),
        };
        let payload = request.encode();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.header.size, 68);
        let expected = [1, 2, 3, 4, 5].map(u32::to_le_bytes);
        assert_eq!(message.body[8..], *expected.as_flattened());
        assert_eq!(PlaceTap::decode(&message), Ok(request));
        let reply = PlaceTapReply {
            id: EventTapId(1),
            events: EventMask::from_bits_retain(2),
        };
        let expected = [0, 1, 2].map(u32::to_le_bytes);
        let payload = ReplyMessage::encode(&reply);
        assert_eq!(payload[32..], *expected.as_flattened());
    }

    #[test]
    fn a_tap_is_switched_and_released_as_recorded() {
        let id = EventTapId(0x46e8_7ccd);
        for (raw, enable) in [(&recorded::ENABLE, true), (&recorded::DISABLE, false)] {
            let enable = WideBool(enable);
            read_and_written(raw, &EnableEventTap { tap: id, enable });
        }
        answered::<EnableEventTap>(&(), &recorded::ENABLE_REPLY);
        let id = EventTapId(0x3d1b_58ba);
        read_and_written(&recorded::RELEASE, &ReleaseEventTap { tap: id });
        answered::<ReleaseEventTap>(&(), &recorded::RELEASE_REPLY);
    }
}
