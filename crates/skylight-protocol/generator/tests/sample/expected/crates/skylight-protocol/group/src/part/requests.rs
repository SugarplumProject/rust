// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::{GetThingReply, PlaceThingReply};
use sugarplum_models::{ArrayReply, Inline, Name, Outside, Place, ThingId, Two, WordsReply};
use sugarplum_skylight_protocol_base::{request};

request! {
    /// `GetThing` (1): gets a thing and its `hue`, as [`SetThings`](crate::SetThings) and `CopyOther` do. *(inferred)*
    ///
    /// - **Request:** 36 bytes, to the connection port.
    /// - **Reply:** [`GetThingReply`](crate::GetThingReply), or a status:
    ///   - 1000 if `id` is no [`ThingId`](sugarplum_models::ThingId). *(recorded)* Seen: 3: 2 in `one`, 1 in `two`.
    ///   - 1001 if Dock has it. *(run)*
    /// - **Samples:** 8: 7 in `one`, 1 in `two`.
    ///
    /// # What Big Sur does
    ///
    /// - The `id` stays. See [the notes](https://sugarplumproject.github.io/macos-internals/notes.html#things). *(binary)*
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
    /// - Request: `id` = `5`.
    /// - Reply: `point` = `[1, 2]`, `hue` = `0x80000000`, `mode` = `0`.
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
    /// - Request: `id` = `0`.
    /// - Reply: the status 1000.
    ///
    /// ```text
    /// request  00120000 24000000 00000000 00000000 00000000 01000000 00000000 01000000
    ///          00000000
    /// ```
    ///
    /// In the book: [GetThing](https://sugarplumproject.github.io/macos-internals/reference/page.html#getthing).
    #[derive(Copy, Eq)]
    GetThing = 1 -> GetThingReply {
        /// The thing. *(recorded)*
        ///
        /// At 32, a `u32`. Seen: `5` (6 times), `0` (once).
        id: ThingId,
    }
}

request! {
    /// `SetThings` (2): sets things.
    ///
    /// - **Request:** 100 to 228 bytes, 88 and 92 in the recordings, to the session or connection port.
    /// - **Reply:** none *(binary)*. A client that asks for one gets a status: 1002 if there are none. *(recorded)*
    /// - **Samples:** 8: 7 in `one`, 1 in `two`.
    ///
    /// # Example
    ///
    /// Two, recorded in `one-1`. Only the start of its memory was saved. Its reply was not saved.
    ///
    /// - Request: `things` = `01000000 02000000`, `more` = `0a0b0c0d 0e …` (the first 5 of 100 bytes), `pair` = `[3, 4]`,
    ///   `key` = `ab`, `a` = `0`, `b` = `1.5`.
    ///
    /// ```text
    /// request  00120080 68000000 00000000 00000000 00000000 02000000 02000000 00000000
    ///          00000000 01000101 08000000 00000000 00000000 01000101 64000000 00000000
    ///          01000000 03000000 04000000 00000000 03000000 61620000 02000000 19000000
    ///          00000000 0000c03f
    /// ```
    ///
    /// In the book: [SetThings](https://sugarplumproject.github.io/macos-internals/reference/other.html#setthings).
    SetThings = 2 -> () {
        /// The pair. *(recorded)*
        ///
        /// At 68, two `u32`.
        pair: Two,
        /// Which. *(recorded)*
        ///
        /// At 84, a text that ends with a NUL. `key_offset` at 76, a `u32`: the string's offset word. The server does not
        /// read it. *(binary)* `key_length` at 80, a `u32`: length of `key` with its NUL, at most 128. *(binary)*
        key: String as Name,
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
        a: f32,
        /// Not understood. *(recorded)*
        ///
        /// At 92 plus `key_length` padded to 4, two `f32`. Seen: at least 9 different values. The memory of 1 sample was
        /// not saved.
        b: f32,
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
    /// In the book: [HasThing](https://sugarplumproject.github.io/macos-internals/reference/page.html#hasthing).
    HasThing = 3 -> bool
}

request! {
    /// `CopyThings` (4): lists things.
    ///
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** [`ArrayReply`](sugarplum_models::ArrayReply) (56 bytes), `all`: the things. *(recorded)* At 28, the
    ///   descriptor of memory with an array ([`ThingId`](sugarplum_models::ThingId)). `count` at 52, a `u32`: the count.
    ///   *(recorded)*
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
    /// In the book: [CopyThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#copythings).
    CopyThings = 4 -> ArrayReply<Self>
}

request! {
    /// `CountThings` (5): counts things.
    ///
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** [`WordsReply`](sugarplum_models::WordsReply) (40 bytes), `count`: Finder has 0. *(recorded)* At 36, a
    ///   `u32`.
    /// - **Samples:** none, because nobody has counted them.
    ///
    /// In the book: [CountThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#countthings).
    CountThings = 5 -> WordsReply<Self, 1>
}

request! {
    /// `PlaceTHING` (6): places a thing.
    ///
    /// - **Request:** 72 bytes, to the connection port.
    /// - **Reply:** [`PlaceThingReply`](crate::PlaceThingReply), or a status:
    ///   - 1000 for a reason that is not known. *(recorded)*
    ///   - 1001 for `both[1]` 3: it is taken. *(recorded)*
    /// - **Samples:** 4 in `one`.
    ///
    /// # Example
    ///
    /// One, recorded in `one-1`. Its reply was not saved.
    ///
    /// - Request: `place` = `[1, 2]`, `size` = `3`, `state` = `0x1`, `both` = `[8, 9]`.
    ///
    /// ```text
    /// request  00120080 48000000 00000000 00000000 00000000 06000000 01000000 03010000
    ///          00000000 00001100 00000000 01000000 01000000 02000000 03000000 01000000
    ///          08000000 09000000
    /// ```
    ///
    /// In the book: [PlaceTHING](https://sugarplumproject.github.io/macos-internals/reference/page.html#placething).
    #[derive(Copy, Eq)]
    PlaceThing = 6 -> PlaceThingReply
    ports {
        /// Where to. *(recorded)*
        ///
        /// At 28, a port descriptor (`MOVE_SEND`).
        port: MoveSend,
    }
    body {
        /// Where it is.
        ///
        /// - `frame.left`: the frame's left. *(recorded)* At 48, an `i32`. It is the first field of `frame` at 48, a
        ///   [`Frame`](https://sugarplumproject.github.io/macos-internals/reference/types.html#frame): the frame. *(run)*
        ///   Seen: always `[1, 2, 3]`.
        /// - `frame.mode`: the frame's mode, a mode. *(recorded)* At 52, a `u32` ([`WireMode`](crate::WireMode)).
        place: Place,
        /// The frame's size. *(recorded)*
        ///
        /// At 56, a `u32`.
        size: u32,
        /// The state. *(recorded)* 1 is `ON`, 2 is `OFF`. Others have no name.
        ///
        /// At 60, a `u32`.
        state: u32,
        /// Two.
        ///
        /// - `one`: the one. *(recorded)* At 64, a `u32`.
        /// - `two`: the two. *(recorded)* At 68, a `u32`.
        both: [u32; 2],
    }
}

request! {
    /// `DrawThing` (8): draws a thing.
    ///
    /// - **Request:** 40 to 104 bytes, to the connection port.
    /// - **Reply:** a status (36 bytes).
    /// - **Samples:** none, because nobody has counted them.
    ///
    /// # Example
    ///
    /// A mask, recorded in `one-1`.
    ///
    /// - Request: `mask` = `01020304 05060708`, `mode` = `0x1`.
    ///
    /// ```text
    /// request  00120000 30000000 00000000 00000000 00000000 08000000 00000000 01000000
    ///          08000000 01020304 05060708 01000000
    /// reply    00120000 24000000 00000000 00000000 00000000 6c000000 00000000 01000000
    ///          00000000
    /// ```
    ///
    /// In the book: [DrawThing](https://sugarplumproject.github.io/macos-internals/reference/page.html#drawthing).
    #[derive(Eq)]
    DrawThing = 8 -> () {
        /// The bits. *(recorded)*
        ///
        /// At 36, bytes. `mask_size` at 32, a `u32`: the mask size. *(recorded)*
        mask: Vec<u8> as Inline,
        /// Its mode, as `ON`. *(recorded)* 1 is `ON`.
        ///
        /// At 36 plus `mask_size` padded to 4, a `u32`.
        mode: u32,
    }
}

request! {
    /// `GetEvents` (10): gets what happened. Only the examples of the formats need it.
    ///
    /// - **Request:** 24 bytes, to the connection port.
    /// - **Reply:** [`ArrayReply`](sugarplum_models::ArrayReply) (56 bytes), `events`: the events. *(recorded)* At 28, the
    ///   descriptor of memory. `events_size` at 52, a `u32`: the events size. *(recorded)*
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
    /// In the book: [GetEvents](https://sugarplumproject.github.io/macos-internals/reference/page.html#getevents).
    GetEvents = 10 -> ArrayReply<Self>
}
