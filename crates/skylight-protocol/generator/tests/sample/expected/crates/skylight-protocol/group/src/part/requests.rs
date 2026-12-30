// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::{CopyThingsReply, CountThingsReply, DrawThing, GetEventsReply, GetThingReply, ListThingsReply, PlaceTHINGReply};
use euclid::{Point2D};
use sugarplum_models::{Box, Dot, Gap, Inline, NoReply, NoneIs, Outside, Text, Two, WideBool};
use sugarplum_models::id::{ThingId};
use sugarplum_skylight_protocol_base::{request};

request! {
    /// `GetThing` (1): gets a thing and its `hue`, as [`SetThings`](crate::SetThings) and `CopyOther` do. *(inferred)*
    ///
    /// - **Request:** 36 bytes, to the connection port.
    /// - **Reply:** [`GetThingReply`](crate::GetThingReply), or a status:
    ///   - 1000 if `thing` is no [`ThingId`](sugarplum_models::id::ThingId). *(recorded)* Seen: 3: 2 in `one`, 1 in `two`.
    ///   - 1001 if Dock has it. *(run)*
    /// - **Samples:** 8: 7 in `one`, 1 in `two`.
    ///
    /// # What Big Sur does
    ///
    /// - The `thing` stays. See [the
    ///   notes](https://sugarplumproject.github.io/macos-internals/reference/find.html#note:things). *(binary)*
    ///
    /// # Rules for callers
    ///
    /// - The client MUST wait. It is slow. *(run)*
    ///
    /// # Rules for the server
    ///
    /// - The server SHOULD NOT wait. It is fast. *(inferred)*
    ///
    /// # Not known
    ///
    /// - What a `hue` is.
    ///
    /// # Examples
    ///
    /// One [`WireMode`](crate::WireMode), recorded in `one-1`.
    ///
    /// - Request: `thing` = `5`.
    /// - Reply: `x` = `1`, `y` = `2`, `hue` = `0x80000000`, `mode` = `0`.
    ///
    /// ```text
    /// request  00120000 24000000 00000000 00000000 00000000 01000000 00000000 01000000
    ///          05000000
    /// reply    00120000 34000000 00000000 00000000 00000000 65000000 00000000 01000000
    ///          00000000 01000000 02000000 00000080 00000000
    /// ```
    ///
    /// No thing, made up.
    ///
    /// - Request: `thing` = `0`.
    /// - Reply: the status 1000.
    ///
    /// ```text
    /// request  00120000 24000000 00000000 00000000 00000000 01000000 00000000 01000000
    ///          00000000
    /// ```
    ///
    /// In the book: [GetThing](https://sugarplumproject.github.io/macos-internals/reference/find.html#GetThing).
    #[derive(Copy, Eq)]
    GetThing = 1 -> GetThingReply {
        /// The thing. *(recorded)*
        ///
        /// At 32, a `u32`. Seen: `5` (6 times), `0` (once).
        thing: ThingId,
    }
}

request! {
    /// `SetThings` (2): sets things.
    ///
    /// - **Request:** 100 to 228 bytes, 88 and 92 in the recordings, to the session or connection port.
    /// - **Reply:** none *(binary)*, or a status: 1002 if there are none. *(recorded)*
    /// - **Samples:** 8: 7 in `one`, 1 in `two`.
    ///
    /// # Example
    ///
    /// Two, recorded in `one-1`. Only the start of its memory was saved. Its reply was not saved.
    ///
    /// - Request: `things` = `01000000 02000000`, `more` = `0a0b0c0d 0e …` (the first 5 of 100 bytes), `pair` = `[3, 4]`,
    ///   `key` = `ab`, `rest` = `[0, 1.5]`.
    ///
    /// ```text
    /// request  00120080 68000000 00000000 00000000 00000000 02000000 02000000 00000000
    ///          00000000 01000101 08000000 00000000 00000000 01000101 64000000 00000000
    ///          01000000 03000000 04000000 00000000 03000000 61620000 02000000 19000000
    ///          00000000 0000c03f
    /// ```
    ///
    /// In the book: [SetThings](https://sugarplumproject.github.io/macos-internals/reference/find.html#SetThings).
    SetThings = 2 -> NoReply {
        /// The pair. *(recorded)*
        ///
        /// At 68, two `u32`.
        pair: Two,
        /// Which. *(recorded)*
        ///
        /// At 84, a text that ends with a NUL. `key_offset` at 76, a `u32`: the string's offset word. The server does not
        /// read it. *(binary)* `key_length` at 80, a `u32`: length of `key` with its NUL, at most 128. *(binary)*
        key: String as Text<128>,
        /// The list. *(recorded)*
        ///
        /// At 28, the descriptor of memory with an array. `count` at 84 plus `key_length` padded to 4, a `u32`: number of
        /// `things`. *(recorded)* Seen: always `2`.
        things: Vec<ThingId> as Outside,
        /// The more. *(recorded)*
        ///
        /// At 44, the descriptor of memory with an array. `more_count` at 88 plus `key_length` padded to 4, a `u32`: the
        /// more count. *(recorded)*
        more: Vec<ThingId> as Outside,
        /// Not understood. *(recorded)*
        ///
        /// At 92 plus `key_length` padded to 4, two `f32`. Seen: at least 9 different values. The memory of 1 sample was
        /// not saved.
        rest: [f32; 2],
    }
}

request! {
    /// `HasThing` (3): asks for a thing.
    ///
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** a boolean (40 bytes), `there`: 1 if it is. *(inferred)* At 36, a `u8`.
    ///   - Or a status: 1000 if there is none. *(recorded)*
    /// - **Samples:** none.
    ///
    /// In the book: [HasThing](https://sugarplumproject.github.io/macos-internals/reference/find.html#HasThing).
    HasThing = 3 -> bool
}

request! {
    /// `CopyThings` (4): lists things.
    ///
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** [`CopyThingsReply`](crate::CopyThingsReply).
    /// - **Samples:** none, because nobody has counted them.
    ///
    /// # Example
    ///
    /// Two things, recorded in `one-1`.
    ///
    /// - Reply: `all` = `[1, 2]`.
    ///
    /// ```text
    /// request  00120000 18000000 00000000 00000000 00000000 04000000
    /// reply    00120080 38000000 00000000 00000000 00000000 68000000 01000000 00000000
    ///          00000000 01000101 08000000 00000000 01000000 02000000
    /// all      01000000 02000000
    /// ```
    ///
    /// In the book: [CopyThings](https://sugarplumproject.github.io/macos-internals/reference/find.html#CopyThings).
    CopyThings = 4 -> CopyThingsReply
}

request! {
    /// `CountThings` (5): counts things.
    ///
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** [`CountThingsReply`](crate::CountThingsReply).
    /// - **Samples:** none, because nobody has counted them.
    ///
    /// In the book: [CountThings](https://sugarplumproject.github.io/macos-internals/reference/find.html#CountThings).
    CountThings = 5 -> CountThingsReply
}

request! {
    /// `PlaceTHING` (6): places a thing.
    ///
    /// - **Request:** 72 bytes, to the connection port.
    /// - **Reply:** [`PlaceTHINGReply`](crate::PlaceTHINGReply), or a status:
    ///   - 1000 for a reason that is not known. *(recorded)*
    ///   - 1001 for `two` 3: it is taken. *(recorded)*
    /// - **Samples:** 4 in `one`.
    ///
    /// # Example
    ///
    /// One, recorded in `one-1`. Its reply was not saved.
    ///
    /// - Request: `frame` = `[1, 2, 3]`, `state` = `0x1`, `one` = `8`, `two` = `9`.
    ///
    /// ```text
    /// request  00120080 48000000 00000000 00000000 00000000 06000000 01000000 03010000
    ///          00000000 00001100 00000000 01000000 01000000 02000000 03000000 01000000
    ///          08000000 09000000
    /// ```
    ///
    /// In the book: [PlaceTHING](https://sugarplumproject.github.io/macos-internals/reference/find.html#PlaceTHING).
    #[derive(Copy, Eq)]
    PlaceTHING = 6 -> PlaceTHINGReply
    ports {
        /// Where to. *(recorded)*
        ///
        /// At 28, a port descriptor (`MOVE_SEND`).
        port: MoveSend,
    }
    body {
        /// The frame. *(run)*
        ///
        /// At 48, 12 bytes. Seen: always `[1, 2, 3]`.
        frame: Box,
        /// The state. *(recorded)* 1 is `ON`, 2 is `OFF`. Others have no name.
        ///
        /// At 60, a `u32` ([`State`](https://sugarplumproject.github.io/macos-internals/reference/find.html#State)).
        state: u32,
        /// The one. *(recorded)*
        ///
        /// At 64, a `u32`.
        one: u32,
        /// The two. *(recorded)*
        ///
        /// At 68, a `u32`.
        two: u32,
    }
}

request! {
    /// What [`DrawThing`](crate::DrawThing) is made from: the fields of its message.
    #[derive(Eq)]
    DrawThing through DrawThingWire = 8 -> () {
        /// The bits. *(recorded)*
        ///
        /// At 36, bytes. `mask_size` at 32, a `u32`: the mask size. *(recorded)*
        mask: Vec<u8> as Inline,
        /// Its mode, as `ON`. *(recorded)* 1 is `ON`.
        ///
        /// At 36 plus `mask_size` padded to 4, a `u32`
        /// ([`State`](https://sugarplumproject.github.io/macos-internals/reference/find.html#State)).
        mode: u32,
    }
}

request! {
    /// `MoveThing` (11): moves a thing.
    ///
    /// - **Request:** 60 bytes, to the connection port.
    /// - **Reply:** a status (36 bytes).
    /// - **Samples:** none, because nobody has counted them.
    ///
    /// # Example
    ///
    /// One, recorded in `one-1`. Its reply was not saved.
    ///
    /// - Request: `place` = `[1, 2]`, `parent` = `0xffffffff`, `space` = `4`, `quick` = `1`, `stay` = `1`, `times` = `7`.
    ///
    /// ```text
    /// request  00120000 3c000000 00000000 00000000 00000000 0b000000 00000000 01000000
    ///          0000803f 00000040 ffffffff 04000000 01000000 01000000 07000000
    /// ```
    ///
    /// In the book: [MoveThing](https://sugarplumproject.github.io/macos-internals/reference/find.html#MoveThing).
    #[derive(Copy, Eq)]
    MoveThing = 11 -> () {
        /// Where to. *(recorded)*
        ///
        /// At 32, two `f32`.
        place: Point2D<f32, Dot>,
        /// The thing that it goes with. *(recorded)*
        ///
        /// At 40, a `u32`. `0xffffffff` means that there is none.
        parent: Option<ThingId> as NoneIs<0xffffffff>,
        /// How far it is from others. *(recorded)*
        ///
        /// At 44, an `i32`.
        space: Gap,
        /// Whether it goes at once. *(recorded)*
        ///
        /// At 48, a `u8`.
        quick: bool,
        /// Whether it stays there. *(recorded)*
        ///
        /// At 52, a `u32`.
        stay: WideBool,
        /// How often it was moved. *(recorded)*
        ///
        /// At 56, a `u32`.
        times: u32,
    }
}

request! {
    /// `GetEvents` (10): gets what happened. Only the examples of the formats need it.
    ///
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** [`GetEventsReply`](crate::GetEventsReply).
    /// - **Samples:** none, because nobody has counted them.
    ///
    /// # Example
    ///
    /// One event, recorded in `one-1`.
    ///
    /// - Reply: `events` = `00000000 21000000 00000003 09400100 14000000 07c00200 3f800000 40000000 06100500 0a0b0c0d 0e`.
    ///
    /// ```text
    /// request  00120000 18000000 00000000 00000000 00000000 0a000000
    /// reply    00120080 38000000 00000000 00000000 00000000 6e000000 01000000 00000000
    ///          00000000 01000101 29000000 00000000 01000000 29000000
    /// ```
    ///
    /// In the book: [GetEvents](https://sugarplumproject.github.io/macos-internals/reference/find.html#GetEvents).
    GetEvents = 10 -> GetEventsReply
}

request! {
    /// `ListThings` (7): lists [`PlaceTHING`](crate::PlaceTHING)'s things.
    ///
    /// - **Client:** `SLSListThings`.
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** [`ListThingsReply`](crate::ListThingsReply).
    /// - **Samples:** none, because nobody has counted them.
    ///
    /// # Examples
    ///
    /// Two things, recorded in `one-1`.
    ///
    /// - Reply: `items` = `[5, 6]`.
    ///
    /// ```text
    /// request  00120000 18000000 00000000 00000000 00000000 07000000
    /// reply    00120000 30000000 00000000 00000000 00000000 6b000000 00000000 01000000
    ///          00000000 02000000 05000000 06000000
    /// ```
    ///
    /// A long list, made up. The entry in the book has its bytes.
    ///
    /// - Reply: `items` = `[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, …]`.
    ///
    /// In the book: [ListThings](https://sugarplumproject.github.io/macos-internals/reference/find.html#ListThings).
    ListThings = 7 -> ListThingsReply
}

impl crate::DrawThing {
    /// The most bytes that `mask` has.
    pub const MAX_MASK: usize = 64;
}
