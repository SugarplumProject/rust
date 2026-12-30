//! Holding back a connection's window updates.

pub use crate::_generated::updates::requests::*;

#[cfg(test)]
mod tests {
    use sugarplum_models::{PortHandle, PortName, UpdateSeed};
    use sugarplum_skylight_protocol_base::message::{Disposition, Message, encode_request};
    use sugarplum_skylight_protocol_base::routine::RequestMessage;

    use super::*;

    #[test]
    fn updates_are_reenabled_as_recorded() {
        // The first two in `goal27-mig-paired`, whose semaphores the relay gives the handle 7.
        let semaphore = PortHandle(7);
        for (local, name, seed) in [(0x1_9733, 0x1_c1d7, 1), (0x1_de0b, 0x1_c14b, 0x12)] {
            #[rustfmt::skip]
        let raw = [
            0x8000_1100, 64, 0, local, 0, 29238, 2,
            0, 0, 0x11_0000,
            name, 0, 0x11_0000,
            0, 1, seed,
        ];
            let raw = raw.map(u32::to_le_bytes).concat();
            let handle = |_, port: PortName, disposition| {
                assert_eq!(disposition, Disposition::MoveSend);
                Ok(if port.0 == 0 {
                    PortHandle::NULL
                } else {
                    semaphore
                })
            };
            let payload = encode_request::<()>(&raw, handle, |_, _, _| unreachable!()).unwrap();
            let request = ReenableUpdateForConnectionSync {
                coalescing: PortHandle::NULL,
                semaphore,
                seed: (seed != 0).then_some(UpdateSeed(seed)),
            };
            let decoded =
                ReenableUpdateForConnectionSync::decode(&Message::parse(&payload).unwrap());
            assert_eq!(decoded, Ok(request));
            // The relay keeps the kinds of the header's port rights, which are the low bits.
            let mut expected = payload;
            expected[..4].copy_from_slice(&0x8000_0000_u32.to_le_bytes());
            assert_eq!(RequestMessage::encode(&request), expected);
        }
    }

    #[test]
    fn a_reenable_request_keeps_its_two_ports_apart() {
        let request = ReenableUpdateForConnectionSync {
            coalescing: PortHandle(4),
            semaphore: PortHandle(7),
            seed: Some(UpdateSeed(0x25)),
        };
        let bytes = RequestMessage::encode(&request);
        assert_eq!(bytes.len(), 64);
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((word(28), word(40), word(60)), (4, 7, 0x25));
        let message = Message::parse(&bytes).unwrap();
        assert_eq!(
            ReenableUpdateForConnectionSync::decode(&message),
            Ok(request)
        );
    }
}
