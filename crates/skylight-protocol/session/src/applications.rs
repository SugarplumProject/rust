//! The applications that clients register, and which of them is the front one.

use std::time::Duration;

use sugarplum_skylight_protocol_base::fields::Seconds;
use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::applications::{replies::*, requests::*, *};

impl UnresponsiveFlags {
    /// The bits that are not understood.
    pub const UNDECODED: Self = Self::from_bits_retain(1 << 0 | 1 << 1 | 1 << 2);
}

wire!(bitflags Field: UnresponsiveFlags);

impl EventAppUnresponsiveStatusReply {
    /// How an app is doing that has not taken its events for this long, or for no time if it does.
    #[must_use]
    pub fn new(unresponsive_for: Duration, flags: UnresponsiveFlags) -> Self {
        Self {
            unresponsive_for: Seconds::from_secs_f32(unresponsive_for.as_secs_f32()),
            flags,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sugarplum_models::ProcessSerialNumber;
    use sugarplum_skylight_protocol_base::message::Message;
    use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

    use super::*;

    #[test]
    fn how_long_an_app_is_unresponsive_is_a_float() {
        let words = |reply: EventAppUnresponsiveStatusReply| {
            reply.encode()[24..]
                .as_chunks()
                .0
                .iter()
                .map(|&word| u32::from_le_bytes(word))
                .collect::<Vec<_>>()
        };
        // The recorded reply for an app that takes its events.
        let responsive =
            EventAppUnresponsiveStatusReply::new(Duration::ZERO, UnresponsiveFlags::empty());
        assert_eq!(words(responsive), [0, 1, 0, 0, 0]);
        let stuck = EventAppUnresponsiveStatusReply::new(
            Duration::from_millis(2500),
            UnresponsiveFlags::from_bits_retain(3),
        );
        assert_eq!(words(stuck), [0, 1, 0, 0x4020_0000, 3]);
    }

    #[test]
    fn the_next_app_is_asked_for_with_a_bare_header_and_answered_with_its_number() {
        let request = GetNextToFrontProcess.encode();
        assert_eq!(request.len(), 24);
        let message = Message::parse(&request).unwrap();
        assert_eq!(
            GetNextToFrontProcess::decode(&message),
            Ok(GetNextToFrontProcess)
        );
        let process = ProcessSerialNumber { high: 1, low: 2 };
        let words = [0, 44, 0, 0, 0, 29449, 0, 1, 0, 1, 2];
        assert_eq!(
            GetNextToFrontProcessReply { process }.encode(),
            words.map(u32::to_le_bytes).concat()
        );
    }
}
