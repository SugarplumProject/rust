//! The routines that hand out shared memory as port rights, and what is known of the pages.
//!
//! Apple's client maps what these routines return. The server stubs make a memory entry for each page
//! (`mach_make_memory_entry_64`) and reply with the send rights, `MOVE_SEND` in every recorded reply but that of
//! `GetRealtimeDisplayDataShmemPort`, which has `COPY_SEND`. WindowServer here has the relay own the pages (`sugarplum_ipc`'s
//! memory messages) and names them by handle.
//!
//! Sizes come from the stubs' `mach_make_memory_entry_64` calls, in SkyLight (`_XGetEventShmem`) and CoreDisplay
//! (`_CGXGetDisplayShmem`, `CoreDisplay_CopyRealtimeDisplayInfoShmem`), both 20G1443. Of what the pages contain, only the
//! [`CursorLocation`] in the scoreboard and the [`RefreshTiming`] have a type here. The rest is handed out zeroed, which is a
//! documented gap and not a layout: the formats in `skylight-protocol/definitions/formats/` list the other fields that are known.

#![forbid(unsafe_code)]

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

use std::time::Duration;

use sugarplum_models::{DesktopPoint, HostTime, MemoryAccess};

// A reply has one port descriptor per page, with the disposition of the recorded one, and nothing else: no NDR record and no status.
pub use _generated::{replies::*, requests::*};

/// What a page is for, and how big it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// `GetEventShmem`'s first page: the scoreboard, mapped read-only by `_CGSScoreboard`. 0x400 bytes. The session has one,
    /// which every client maps. It starts with the [`CursorLocation`].
    EventScoreboard,
    /// `GetEventShmem`'s second page, made for the client's audit token (`WSEventSourceCreateGraphShmem...`):
    /// the event source's graph, read through `_CGSEventSourceShmemCreateFromMemoryEntry`. 0x3c8 bytes.
    EventSource,
    /// `GetDisplayShmem`'s first page: `gDisplayState`. 0x28 bytes.
    DisplayState,
    /// `GetDisplayShmem`'s second page: `gCGXDisplayROInfo`. 0x17800 bytes.
    DisplayReadOnlyInfo,
    /// `GetDisplayShmem`'s third page, from the callbacks table. 0x1781c bytes.
    DisplayCallbacks,
    /// `GetRealtimeDisplayInfoShmem`'s page: the realtime display info. 0x1408 bytes.
    RealtimeDisplayInfo,
    /// `GetRealtimeDisplayDataShmemPort`'s page. Its size is not known: one page, provisional.
    RealtimeDisplayData,
    /// `GetWindowShmemReference`'s page: the state of a window, for a client that may not own it. 0x28 bytes, as the page that
    /// `CreateWindow` gives the owner.
    WindowState,
}

impl Page {
    /// The size the server makes the entry with, in bytes, before the kernel rounds it to pages.
    #[must_use]
    pub const fn size(self) -> u32 {
        match self {
            Self::EventScoreboard => 0x400,
            Self::EventSource => 0x3c8,
            Self::DisplayState | Self::WindowState => 0x28,
            Self::DisplayReadOnlyInfo => 0x1_7800,
            Self::DisplayCallbacks => 0x1_781c,
            Self::RealtimeDisplayInfo => 0x1408,
            Self::RealtimeDisplayData => 0x1000,
        }
    }

    /// How the client may map the page: read-only only where the client is known to map it read-only, read-write
    /// otherwise (a read-only entry cannot be mapped writable, and the client asserts when its map fails). Each
    /// `mach_vm_map` below is in 20G1443's SkyLight; its current and maximum protection are immediates (1 is
    /// `VM_PROT_READ`, 3 is read-write).
    ///
    /// - [`Page::EventScoreboard`]: read-only, `CGSScoreboard` (size 0x400, protection 1).
    /// - [`Page::EventSource`]: read-only, `CGSEventSourceShmemCreateFromMemoryEntry` (0x3c8, 1).
    /// - [`Page::DisplayState`]: **read-write**, `initDisplayState` (0x28, protection 3), which asserts that the map
    ///   succeeds: observed failing under Darling when the entry was read-only.
    /// - [`Page::DisplayReadOnlyInfo`] and [`Page::DisplayCallbacks`]: read-only, `initDisplayState` (0x2f00 and 0x2f1c, 1).
    /// - [`Page::RealtimeDisplayData`]: read-only, `WS::RealtimeDisplayDataMapping::shmem` (0x40, 1).
    /// - [`Page::RealtimeDisplayInfo`]: read-write, the protection the client maps it with is not established: it is
    ///   mapped by CoreDisplay's `CoreDisplay_CopyRealtimeDisplayInfoShmem`, not by anything in SkyLight.
    /// - [`Page::WindowState`]: read-only, as the entry that Big Sur makes for this routine.
    #[must_use]
    pub const fn access(self) -> MemoryAccess {
        match self {
            Self::DisplayState | Self::RealtimeDisplayInfo => MemoryAccess::ReadWrite,
            Self::EventScoreboard
            | Self::EventSource
            | Self::DisplayReadOnlyInfo
            | Self::DisplayCallbacks
            | Self::RealtimeDisplayData
            | Self::WindowState => MemoryAccess::ReadOnly,
        }
    }
}

/// Where the pointer is, as the scoreboard ([`Page::EventScoreboard`]) holds it: what `SLSGetCurrentCursorLocation` returns
/// without asking the server. Two `f32`, x and then y, in the screen points that events carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorLocation(pub DesktopPoint);

impl CursorLocation {
    /// Where in the page it is.
    pub const OFFSET: u32 = 0;

    /// Its bytes in the page.
    #[must_use]
    pub const fn encode(self) -> [u8; 8] {
        let mut bytes = [0; 8];
        let (x, y) = bytes.split_at_mut(4);
        x.copy_from_slice(&(self.0.x as f32).to_le_bytes());
        y.copy_from_slice(&(self.0.y as f32).to_le_bytes());
        bytes
    }
}

/// When the display refreshes, as [`Page::RealtimeDisplayData`] holds it. SkyLight answers an app's questions about it from the
/// page, without asking the server, but only while the page says that it is valid. This always does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefreshTiming {
    /// When the display last refreshed.
    pub last_refresh: HostTime,
    /// The time from one refresh to the next.
    pub interval: Duration,
}

impl RefreshTiming {
    /// Where in the page it is.
    pub const OFFSET: u32 = 0x8;

    /// Its bytes in the page, up to the end of what the client maps: both times in nanoseconds and again in the units of
    /// `mach_absolute_time`, which are nanoseconds on Intel, then a gap and the three headrooms, all zero, and the valid byte.
    #[must_use]
    pub fn encode(self) -> [u8; 0x38] {
        const VALID: usize = 0x3c - RefreshTiming::OFFSET as usize;
        let interval = u64::try_from(self.interval.as_nanos()).unwrap_or(u64::MAX);
        let times = [interval, self.last_refresh.as_nanos()].map(u64::to_le_bytes);
        let mut bytes = [0; 0x38];
        let (fields, _) = bytes.as_chunks_mut();
        for (field, time) in fields.iter_mut().zip(times.iter().chain(&times)) {
            *field = *time;
        }
        bytes[VALID] = 1;
        bytes
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{MessageId, PortHandle};
    use sugarplum_skylight_protocol_base::message::Message;
    use sugarplum_skylight_protocol_base::routine::ReplyMessage;

    use super::*;

    #[test]
    fn the_replies_name_one_handle_per_page_with_move_send() {
        let handles = |n| {
            (0..n)
                .map(|i| PortHandle::memory(i).unwrap())
                .collect::<Vec<_>>()
        };
        let [a, b] = handles(2)[..] else {
            unreachable!()
        };
        let payload = ReplyMessage::encode(&GetEventShmemReply {
            scoreboard: a,
            event_source: b,
        });
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.header.size, 52);
        assert_eq!(message.header.id, MessageId(29906));
        assert_eq!(message.port(0), Some(a));
        assert_eq!(message.port(1), Some(b));
        let [a, b, c] = handles(3)[..] else {
            unreachable!()
        };
        let payload = ReplyMessage::encode(&GetDisplayShmemReply {
            state: a,
            read_only_info: b,
            callbacks: c,
        });
        assert_eq!(Message::parse(&payload).unwrap().header.size, 64);
        let payload = ReplyMessage::encode(&GetRealtimeDisplayInfoShmemReply { info: a });
        assert_eq!(Message::parse(&payload).unwrap().header.size, 40);
    }

    #[test]
    fn the_page_sizes_are_the_ones_the_stubs_make_entries_with() {
        assert_eq!(Page::EventScoreboard.size(), 0x400);
        assert_eq!(Page::EventSource.size(), 968);
        assert_eq!(Page::DisplayState.size(), 40);
        assert_eq!(Page::DisplayReadOnlyInfo.size(), 96_256);
        assert_eq!(Page::DisplayCallbacks.size(), 96_284);
        assert_eq!(Page::RealtimeDisplayInfo.size(), 5128);
        assert_eq!(Page::WindowState.size(), 40);
    }

    #[test]
    fn whole_replies_have_their_pages_in_order() {
        fn payload<const N: usize>(words: [u32; N]) -> Vec<u8> {
            words.map(u32::to_le_bytes).concat()
        }
        let (complex, move_send) = (0x8000_0000, 0x11_0000);
        let event = GetEventShmemReply {
            scoreboard: PortHandle(4),
            event_source: PortHandle(5),
        };
        #[rustfmt::skip]
    let expected = [
        complex, 52, 0, 0, 0, 29906, 2,
        4, 0, move_send,
        5, 0, move_send,
    ];
        assert_eq!(event.encode(), payload(expected));
        let display = GetDisplayShmemReply {
            state: PortHandle(4),
            read_only_info: PortHandle(5),
            callbacks: PortHandle(6),
        };
        #[rustfmt::skip]
    let expected = [
        complex, 64, 0, 0, 0, 32106, 3,
        4, 0, move_send,
        5, 0, move_send,
        6, 0, move_send,
    ];
        assert_eq!(display.encode(), payload(expected));
        let realtime = GetRealtimeDisplayInfoShmemReply {
            info: PortHandle(4),
        };
        assert_eq!(
            realtime.encode(),
            payload([complex, 40, 0, 0, 0, 29907, 1, 4, 0, move_send])
        );
    }

    #[test]
    fn the_refresh_timing_is_where_skylight_reads_it() {
        let timing = RefreshTiming {
            last_refresh: HostTime::from_nanos(0x0102_0304_0506_0708),
            interval: Duration::from_nanos(33_333_333),
        };
        let mut page = [0; 0x40];
        page[RefreshTiming::OFFSET as usize..].copy_from_slice(&timing.encode());
        let time = |at: usize| u64::from_le_bytes(page[at..at + 8].try_into().unwrap());
        assert_eq!([0x8, 0x18].map(time), [33_333_333; 2]);
        assert_eq!([0x10, 0x20].map(time), [0x0102_0304_0506_0708; 2]);
        assert_eq!(page[0x3c], 1, "valid");
        assert_eq!(page[..0x8], [0; 0x8]);
        assert_eq!(page[0x28..0x3c], [0; 0x14], "a gap and the headrooms");
        assert_eq!(page[0x3d..], [0; 3]);
    }

    #[test]
    fn the_whole_reply_of_the_display_data_port() {
        let words = [0x8000_0000, 40, 0, 0, 0, 29803, 1, 7, 0, 0x13_0000_u32];
        let page = PortHandle(7);
        let reply = GetRealtimeDisplayDataShmemPortReply { page }.encode();
        assert_eq!(reply, words.map(u32::to_le_bytes).concat());
    }
}
