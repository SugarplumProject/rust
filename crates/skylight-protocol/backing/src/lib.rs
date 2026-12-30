//! The routines of a window's backing: the memory Apple's client maps and draws a window into, and how it tells the
//! server what it drew.
//!
//! The server hands out two memory objects for a window: an info page whose first word is a generation
//! ([`GetWindowBackingInfo`]) and the pixels ([`GetWindowBackingPort`]). On every lock of the backing the client compares
//! that word with the one it cached and, if it differs, asks for the pixels again. It reports what it drew with
//! [`FlushRegion`], and [`SynchronizeWindowBackingStore`] is the barrier after which it may draw again.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired` and `-2`, `-3`, `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443.

#![forbid(unsafe_code)]

mod requests;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

pub use _generated::{replies::*, *};
pub use requests::*;

#[cfg(test)]
mod tests {
    use sugarplum_models::{PortHandle, RowBytes};
    use sugarplum_skylight_protocol_base::routine::ReplyMessage;

    use super::*;

    #[test]
    fn whole_replies_send_the_port_with_move_send() {
        let info = GetWindowBackingInfoReply {
            page: PortHandle(2),
        };
        let expected = [0x8000_0000, 40, 0, 0, 0, 29383, 1, 2, 0, 0x11_0000];
        assert_eq!(info.encode(), expected.map(u32::to_le_bytes).concat());

        for (has_alpha, word) in [(true, 1), (false, 0)] {
            let port = GetWindowBackingPortReply {
                pixels: PortHandle(2),
                size: 0x4_0000_0003,
                row_bytes: RowBytes(5),
                has_alpha,
            };
            #[rustfmt::skip]
        let expected = [
            0x8000_0000, 64, 0, 0, 0, 29384, 1,
            2, 0, 0x11_0000,
            0, 1, 3, 4, 5, word,
        ];
            assert_eq!(port.encode(), expected.map(u32::to_le_bytes).concat());
        }
    }
}
