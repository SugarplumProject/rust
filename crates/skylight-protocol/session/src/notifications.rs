//! What a connection is told of: its interests, its notification bits and masks, and the broadcasts.

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::notifications::{replies::*, requests::*, *};

wire!(newtype Field: NotificationKind);

wire!(newtype Field: InterestOperation);

impl NotificationKind {
    /// Dock's `newo`, once at each launch, by the four bytes it carries. What it says is not understood.
    pub const DOCK_STARTED: Self = Self(1200);
    /// The Dock's rectangle changed: the payload is the body of a
    /// [`SetDockRectWithReason`](crate::SetDockRectWithReason) after the NDR record.
    pub const DOCK_RECT: Self = Self(1201);
    /// A status item is in the menu bar now: the payload is its window number. Only the connection that owns the item gets it.
    pub const STATUS_ITEM_SHOWN: Self = Self(1310);
    /// The menu bar has no more room for a status item, with the same payload. Read from the server's binary.
    pub const STATUS_ITEM_HIDDEN: Self = Self(1311);
    /// The cursor is hidden now. Every connection gets it, without a payload.
    pub const CURSOR_HIDDEN: Self = Self(1507);
    /// The cursor is shown, whether it was hidden before or not. Every connection gets it, without a payload.
    pub const CURSOR_SHOWN: Self = Self(1508);

    /// The kinds a client may post itself ([`PostBroadcastNotification`]). Only the first three are in the recording.
    pub const BROADCASTS: [Self; 7] = [
        Self::DOCK_STARTED,
        Self::DOCK_RECT,
        Self(1202),
        Self(1204),
        Self(1205),
        Self(1207),
        Self(1208),
    ];
}

wire!(bitflags Field: ProcessNotificationMask);

wire!(bitflags u64: GestureMask);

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

#[cfg(test)]
mod tests {
    use sugarplum_models::PortHandle;
    use sugarplum_skylight_protocol_base::message::{
        Message, MessageBuilder, MigError, encode_request,
    };
    use sugarplum_skylight_protocol_base::routine::RequestMessage;

    use super::*;

    /// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of
    /// each kernel-delivered message, Calculator's connection where a routine has one) and the replies it built.
    mod recorded {
        pub(super) const SET_CONNECTION_INTERESTS: [u8; 48] = [
            0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x9b, 0x96, 0x01, 0x00, 0x0f, 0x66,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x8b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x88, 0x03, 0x00, 0x00, 0x8b, 0x03,
            0x00, 0x00, 0x8a, 0x03, 0x00, 0x00,
        ];
    }

    /// The payload the relay forwards for a recorded request.
    fn forwarded(raw: &[u8]) -> Vec<u8> {
        encode_request::<()>(raw, |_, _, _| Ok(PortHandle(5)), |_, _, _| unreachable!()).unwrap()
    }

    #[test]
    fn a_wrong_sized_list_is_refused() {
        let mut payload = forwarded(&recorded::SET_CONNECTION_INTERESTS);
        // The count says 2, the message holds 3 words.
        payload[32..36].copy_from_slice(&2u32.to_le_bytes());
        let message = Message::parse(&payload).unwrap();
        assert_eq!(
            SetConnectionNotifyInterests::decode(&message),
            Err(MigError::BadArguments)
        );
    }

    #[test]
    fn a_broadcast_is_as_long_as_its_count_padded_to_four() {
        let decoded = |count: u32, bytes: &[u8]| {
            let body = [
                &[0; 8][..],
                &1200_u32.to_le_bytes(),
                &count.to_le_bytes(),
                bytes,
            ]
            .concat();
            let payload = MessageBuilder::request(PostBroadcastNotification::ID)
                .body(&body)
                .build();
            PostBroadcastNotification::decode(&Message::parse(&payload).unwrap())
                .map(|post| post.payload)
        };
        assert_eq!(decoded(0, &[]), Ok(vec![]));
        assert_eq!(decoded(3, b"abc\0"), Ok(b"abc".to_vec()));
        assert_eq!(decoded(0x4000, &[1; 0x4000]), Ok(vec![1; 0x4000]));
        for (count, bytes) in [
            (4, &b"abcdefgh"[..]),
            (5, b"abcd"),
            (u32::MAX, b"abcd"),
            (0x4001, &[1; 0x4004]),
        ] {
            assert_eq!(
                decoded(count, bytes),
                Err(MigError::BadArguments),
                "{count}"
            );
        }
    }
}
