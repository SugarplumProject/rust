"""What the self-test of generate-protocol.py reads, and what it has to write for that."""

EXPORT = """{"format": 6, "table": [],
"formats": {
"Page": {"kind": "memory", "sent_by": "server", "from": "GetThing.page", "size": 64, "size_chosen": true, "mapped": 32, "evidence": "binary"},
"Drawing": {"kind": "sequence", "sent_by": "client", "summary": "How to draw.", "summary_evidence": "mac", "parts": [
 {"title": "Start", "steps": [{"routine": "GetThing", "only": "Finder", "text": "Gives a [Mode].", "evidence": "mac"}]},
 {"title": "Go on", "repeats": true, "steps": [{"title": "Draw", "text": "If it can.", "evidence": "run"}]}]},
"Mode": {"kind": "data", "sent_by": "both", "summary": "A mode is two words.", "panels": [
 {"title": "A mode", "summary": "Two words.", "fields": [
  {"name": "word", "at": 0, "type": "u32", "wire": "u32", "big_endian": true, "seen": "3", "meaning": "A word.", "evidence": "mac"},
  {"name": "rest", "at": null, "repeats": "Each bit", "meaning": "The rest.", "note": "Often none.", "evidence": "mac"}]},
 {"title": "Each bit", "fields": [{"name": "bit", "bits": [0, 3], "evidence": "mac", "values": [{"value": 1, "meaning": "On.", "evidence": "run"}]}]}],
 "examples": [{"title": "one mode", "from": "recorded", "recording": "one-1", "bytes": "00000003", "values": [["word", 3], ["rest", null]]}],
 "facts": [{"text": "It is short.", "evidence": "mac"}]},
"Event": {"summary": "An event.", "panels": [
 {"title": "Every event", "fields": [{"name": "format", "at": 0, "type": "u32", "wire": "u32", "evidence": "mac"}]},
 {"title": "Mouse", "fields": [
  {"name": "type", "key": 9, "type": "EventType", "wire": "u32", "meaning": "See [EventType] and [ThingId].", "evidence": "mac"},
  {"name": "unknown_3", "key": 3, "type": "i32", "wire": "i32", "times": 15, "unknown": "", "evidence": "mac", "seen": "0 or 1", "note": "Apple calls it `it`."}]},
 {"title": "Others", "fields": [
  {"name": "text", "key": 5, "type": "u32", "wire": "u32", "list": true, "events": "key, scroll", "meaning": "Text.", "evidence": "inferred"},
  {"name": "blob", "key": 6, "type": "bytes", "events": "posted events", "meaning": "Bytes.", "evidence": "binary"},
  {"name": "place", "key": 7, "type": "f32", "wire": "f32", "times": 2, "big_endian": true, "events": "types 1 and 2", "meaning": "Where.", "evidence": "run"},
  {"name": "phase", "key": 8, "type": "u64", "wire": "u64", "events": "all", "evidence": "public", "seen": "0",
   "values": [{"value": 0, "meaning": "No phase.", "evidence": "mac"}, {"value": 1, "meaning": "Began.", "evidence": "public"}]}]}],
 "examples": [{"title": "one event", "from": "made", "bytes": "000000030a0b", "values": [["format", 3], ["type", 20], ["blob", "0a0b0c0d0e"], ["place", [1, 2]]]}]}},
"types": {"EventType": {"kind": "enum", "other_values": "Not sent.", "other_values_evidence": "binary", "wire": "u32", "values": [{"value": 0, "name": "NULL", "apple": "kNull", "meaning": "None. It is `0`.", "evidence": "public"},
  {"value": 20, "name": "GONE", "meaning": "Gone.", "evidence": "mac"}]},
 "ThingId": {"summary": "Names a thing.", "apple": {"name": "CGThing", "source": "public", "where": "Thing.h"}, "life": {"made_by": "[GetThing].", "ends_with": "The end.", "evidence": "binary"},
  "rules": [{"who": "server", "level": "MUST", "text": "keep it", "why": "It is asked for.", "evidence": "public"}], "unknowns": ["Its color."]},
 "Mode": {"kind": "flags", "summary": "What is on.", "apple": {"name": "Mode", "source": "community", "where": "Mode.h"},
  "values": [{"bit": 1, "name": "ON", "apple": "kOn", "meaning": "On.", "evidence": "mac"}, {"bit": 2, "name": null, "unknown": "Off.", "evidence": "run"}]},
 "State": {"kind": "enum", "hex": true, "values": [{"value": 1, "name": "ON", "meaning": "On.", "evidence": "mac"}, {"value": 2, "name": "OFF", "meaning": "Off.", "evidence": "mac"}, {"value": 30, "name": null, "unknown": "", "evidence": "mac"}]},
 "Frame": {"kind": "struct", "size": 12, "apple": {"name": "Frame", "source": "binary", "where": "in SkyLight"}, "fields": [{"name": "left", "type": "i32"}, {"name": "mode", "type": "Mode"}, {"name": "size", "type": "u32"}]},
 "Pair": {"kind": "struct", "size": 8, "fields": [{"name": "high", "type": "u32"}, {"name": "low", "type": "u32"}]}},
"routines": {
 "GetThing": {"id": 1, "summary": "Gets a thing and its `color`, as [SetThings] and [CopyOther] do.", "summary_evidence": "inferred",
  "errors": [{"code": 1000, "when": "`thing` is no [ThingId].", "refused": {"one": 2, "two": 1}}, {"code": 1001, "when": "Dock has it.", "evidence": "run"}],
  "samples": {"one": 7}, "facts": [{"text": "The `thing` stays. See [the notes](note:things).", "evidence": "binary"}],
  "rules": [{"who": "client", "level": "MUST", "text": "wait", "why": "It is slow.", "evidence": "run"},
   {"who": "server", "level": "MUST NOT", "text": "wait", "why": "It is fast.", "evidence": "inferred"}],
  "unknowns": ["What a `color` is."],
  "vectors": [{"title": "one [Mode]", "from": "recorded", "recording": "one-1", "request_values": {"thing": 5}, "reply_values": {"x": 1, "y": 2, "color": 2147483648, "unknown_44": 0}},
   {"title": "no thing", "from": "made", "status": 1000, "request_values": {"thing": 0}, "reply_values": {}},
   {"title": "a long one", "from": "made", "request": "LONG", "request_values": {"thing": 0}, "reply_values": {}}],
  "request": {"size": 36, "fields": [{"name": "thing", "type": "ThingId", "wire": "u32", "seen": {"values": [[5, 6], [0, 1]]}}]},
  "reply": {"size": 48, "fields": [{"name": "x", "type": "i32", "meaning": "Across."}, {"name": "y", "type": "i32", "meaning": "Down.", "evidence": "inferred"},
   {"name": "color", "type": "Mode", "meaning": "Probably its color.", "evidence": "inferred", "hex": true},
   {"name": "unknown_44", "type": "Mode", "unknown": "A [mode](note:mode)."}]}},
 "SetThings": {"id": 2, "summary": "Sets things.", "one_way_evidence": "binary", "samples": {"one": 7, "two": 1}, "errors": [{"code": 1002, "when": "There are none."}], "reply": null,
  "vectors": [{"title": "two", "from": "recorded", "recording": "one-1", "cut": true, "no_reply": true,
   "request": "SIZES", "request_memory": ["0100000002000000", "0a0b0c0d0e"],
   "request_values": {"list": [1, 2], "pair": [3, 4], "key_offset": 0, "key_length": 3, "key": "ab", "count": 2, "more_count": 25, "unknown_80": [0, 1.5]}, "reply_values": {}}],
  "request": {"size": [60, 188], "recorded_sizes": [60, 64], "fields": [{"name": "list", "type": "ThingId", "in": "memory", "list": true}, {"name": "pair", "type": "Pair"},
   {"name": "key_offset", "type": "u32", "ignored": "Not read.", "evidence": "binary"}, {"name": "key_length", "type": "u32", "length_of": "key"},
   {"name": "key", "type": "str", "wire": "text", "max": 128, "meaning": "Which."}, {"name": "count", "type": "u32", "count_of": "list", "seen": {"values": [[2, 7]]},
    "after": [{"count": "key_length", "each": 1, "padded": true}], "meaning": "Number of `list`."},
   {"name": "more", "type": "ThingId", "in": "memory", "list": true}, {"name": "more_count", "type": "u32", "count_of": "more"},
   {"name": "unknown_80", "type": "u32", "times": 2, "unknown": "", "seen": {"distinct": 9, "at_least": true, "not_saved": 1}}]}},
 "HasThing": {"id": 3, "summary": "Asks for a thing.", "errors": [{"code": 1000, "when": "There is none."}], "request": {"fields": []},
  "reply": {"size": 40, "fields": [{"name": "there", "type": "u8", "wire": "u8", "meaning": "1 if it is.", "evidence": "inferred"}]}},
 "CopyThings": {"id": 4, "summary": "Lists things.", "errors": [], "request": {"fields": []}, "reply": {"size": 60, "fields": [
  {"name": "all", "type": "ThingId", "in": "memory", "list": true, "meaning": "The things."}, {"name": "count", "type": "u32", "count_of": "all"}]}},
 "CountThings": {"id": 5, "summary": "Counts things.", "errors": [], "request": {"fields": []},
  "reply": {"size": 40, "fields": [{"name": "count", "type": "u32", "wire": "u32", "meaning": "Finder has 0."}]}},
 "PlaceTHING": {"id": 6, "summary": "Places a thing.", "errors": [{"code": 1000, "when": "Not known."}, {"code": 1001, "when": "For `two` 3: it is taken."}],
  "vectors": [{"title": "one", "from": "recorded", "recording": "one-1", "request_values": {"frame": [1, 2, 3], "state": 1, "one": 8, "two": 9}, "reply_values": {}}],
  "request": {"fields": [{"name": "tap", "type": "port", "in": "port", "right": "MOVE_SEND", "meaning": "Where to."}, {"name": "frame", "type": "Frame", "evidence": "run", "seen": {"values": [[[1, 2, 3], 4]]}}, {"name": "state", "type": "State"},
   {"name": "one", "type": "u32"}, {"name": "two", "type": "u32"}]},
  "reply": {"size": 64, "fields": [{"name": "old", "type": "port", "in": "port", "right": "COPY_SEND", "meaning": "The old one."},
   {"name": "new", "type": "port", "in": "port", "right": "MOVE_SEND", "meaning": "The new one."}, {"name": "thing", "type": "ThingId"}]}},
 "ListThings": {"id": 7, "summary": "Lists [PlaceTHING]'s things.", "errors": [], "request": {"fields": []}, "reply": {"size": [40, 80], "fields": [{"name": "things", "type": "ThingId"}]}},
 "CopyOther": {}
}}"""
SETTINGS = """only_in_book = ["Page", "Drawing", "State", "Frame"]
subjects = { "group/part" = ["GetThing", "SetThings", "HasThing", "CopyThings", "CountThings", "PlaceTHING", "ListThings"] }
book = { "group/part" = "page", SetThings = "other", Mode = "formats/modes", Event = "formats/events" }
formats = { Mode = "WireMode", Event = "EventRecord" }
types = { Mode = "WireMode", Pair = "Two", State = "u32" }
codecs = { memory_list = "Outside", text = "Name" }
topics = { "note:things" = "notes.html#things", "note:mode" = "modes.html" }
names = { thing = "id" }
joined = { point = { fields = ["x", "y"], each = "i32", type = "Point", doc = "A place." } }
[events]
names = { 3 = "THREE", 5 = "TEXT", 6 = "BLOB", 7 = "PLACE", 8 = "PHASE", 9 = "TYPE" }
groups = { Mouse = "mouse events" }
docs = { 6 = "Ours." }
[use]
sugarplum_models = ["ArrayReply", "Outside", "Name", "EventType", "Place", "Point", "ThingId", "Two", "WordsReply"]
sugarplum_skylight_protocol_group = ["WireMode"]
"sugarplum_skylight_protocol_connection::event_stream" = ["EventRecord", "FieldId"]
[not]
Copy = ["String", "Vec"]
Eq = ["Two"]
[routines.CountThings]
reply = "WordsReply<Self, 1>"
[routines.ListThings]
client = "`SLSListThings`"
by_hand = "it has none"
reply_by_hand = "it has a list"
[routines.PlaceTHING]
name = "PlaceThing"
joined = { place = { fields = ["frame.left", "frame.mode"], each = ["i32", "Mode"], type = "Place", doc = "Where it is." }, both = { fields = ["one", "two"], each = "u32", type = "[u32; 2]", doc = "Two." } }
request = { tap = { name = "port" }, frame = { split = true }, "frame.size" = { name = "size" } }
reply_fields = { old = { constant = "NULL" } }
[routines.GetThing.reply_fields]
color = { name = "hue" }
unknown_44 = { name = "mode", doc = "Ours." }
[routines.SetThings.request]
list = { name = "things" }
unknown_80 = { names = ["a", "b"] }
"""
REQUESTS = """
request! {
    /// `GetThing` (1): gets a thing and its `hue`, as [`SetThings`](crate::SetThings) and `CopyOther` do. *(inferred)*
    ///
    /// - **Request:** 36 bytes, to the connection port.
    /// - **Reply:** [`GetThingReply`](crate::GetThingReply), or a status:
    ///   - 1000 if `id` is no [`ThingId`](sugarplum_models::ThingId). *(recorded)* Seen: 3: 2 in `one`, 1 in `two`.
    ///   - 1001 if Dock has it. *(run)*
    /// - **Samples:** 7 in `one`.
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
    /// - The server MUST NOT wait. It is fast. *(inferred)*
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
    /// request  01010101 01010101 01010101 01010101 01010101 01010101 01010101 01010101
    ///          01010101
    /// reply    02020202 02020202 02020202 02020202 02020202 02020202 02020202 02020202
    ///          02020202 02020202
    /// ```
    ///
    /// No thing, made up.
    ///
    /// - Request: `id` = `0`.
    /// - Reply: the status 1000.
    ///
    /// ```text
    /// request  01010101 01010101 01010101 01010101 01010101 01010101 01010101 01010101
    ///          01010101
    /// ```
    ///
    /// A long one, made up. The entry in the book has its bytes.
    ///
    /// - Request: `id` = `0`.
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
    /// - **Request:** 60 to 188 bytes, 60 and 64 in the recordings, to the connection port.
    /// - **Reply:** none *(binary)*. A client that asks for one gets a status: 1002 if there are none. *(recorded)*
    /// - **Samples:** 8: 7 in `one`, 1 in `two`.
    ///
    /// # Example
    ///
    /// Two, recorded in `one-1`. Only the start of its memory was saved. Its reply was not saved.
    ///
    /// - Request: `things` = `[1, 2]`, `pair` = `[3, 4]`, `key` = `ab`, `more` = `0a0b0c0d 0e …` (the first 5 of 100
    ///   bytes), `a` = `0`, `b` = `1.5`.
    ///
    /// ```text
    /// request  00000000 00000000 00000000 00000000 00000000 00000000 00000000 00000000
    ///          00000000 00000000 00000000 08000000 00000000 00000000 00000000 00000000
    ///          00000000 64000000 00000000 00000000 00000000 00000000 00000000 00000000
    ///          00000000 00000000 00000000
    /// things   01000000 02000000
    /// ```
    ///
    /// In the book: [SetThings](https://sugarplumproject.github.io/macos-internals/reference/other.html#setthings).
    SetThings = 2 -> () {
        /// The pair. *(recorded)*
        ///
        /// At 36, a `u32`.
        pair: Two,
        /// Which. *(recorded)*
        ///
        /// At 48, a text that ends with a NUL. `key_offset` at 40, a `u32`: not read. *(binary)* `key_length` at 44, a
        /// `u32`: the key length. *(recorded)*
        key: String as Name,
        /// The list. *(recorded)*
        ///
        /// At 32, the descriptor of memory with an array. `count` at 52 plus `key_length` padded to 4, a `u32`: number of
        /// `things`. *(recorded)* Seen: always `2`.
        things: Vec<ThingId> as Outside,
        /// The more. *(recorded)*
        ///
        /// At 56, the descriptor of memory with an array. `more_count` at 60, a `u32`: the more count. *(recorded)*
        more: Vec<ThingId> as Outside,
        /// Not understood. *(recorded)*
        ///
        /// At 64, two `u32`. Seen: at least 9 different values. The memory of 1 sample was not saved.
        a: u32,
        /// Not understood. *(recorded)*
        ///
        /// At 64, two `u32`. Seen: at least 9 different values. The memory of 1 sample was not saved.
        b: u32,
    }
}

request! {
    /// `HasThing` (3): asks for a thing.
    ///
    /// - **Request:** 40 bytes, to the connection port.
    /// - **Reply:** a boolean (40 bytes), `there`: 1 if it is. *(inferred)* At 32, a `u8`.
    ///   - Or a status: 1000 if there is none. *(recorded)*
    /// - **Samples:** none.
    ///
    /// In the book: [HasThing](https://sugarplumproject.github.io/macos-internals/reference/page.html#hasthing).
    HasThing = 3 -> bool
}

request! {
    /// `CopyThings` (4): lists things.
    ///
    /// - **Request:** 40 bytes, to the connection port.
    /// - **Reply:** [`ArrayReply`](sugarplum_models::ArrayReply) (60 bytes), `all`: the things. *(recorded)* At 32, the
    ///   descriptor of memory with an array ([`ThingId`](sugarplum_models::ThingId)). `count` at 36, a `u32`: the count.
    ///   *(recorded)*
    /// - **Samples:** none.
    ///
    /// In the book: [CopyThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#copythings).
    CopyThings = 4 -> ArrayReply<Self>
}

request! {
    /// `CountThings` (5): counts things.
    ///
    /// - **Request:** 40 bytes, to the connection port.
    /// - **Reply:** [`WordsReply`](sugarplum_models::WordsReply) (40 bytes), `count`: Finder has 0. *(recorded)* At 32, a
    ///   `u32`.
    /// - **Samples:** none.
    ///
    /// In the book: [CountThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#countthings).
    CountThings = 5 -> WordsReply<Self, 1>
}

request! {
    /// `PlaceTHING` (6): places a thing.
    ///
    /// - **Request:** 40 bytes, to the connection port.
    /// - **Reply:** [`PlaceThingReply`](crate::PlaceThingReply), or a status:
    ///   - 1000 for a reason that is not known. *(recorded)*
    ///   - 1001 for `both[1]` 3: it is taken. *(recorded)*
    /// - **Samples:** none.
    ///
    /// # Example
    ///
    /// One, recorded in `one-1`.
    ///
    /// - Request: `place` = `[1, 2]`, `size` = `3`, `state` = `1`, `both` = `[8, 9]`.
    ///
    /// ```text
    /// request  01010101 01010101 01010101 01010101 01010101 01010101 01010101 01010101
    ///          01010101
    /// ```
    ///
    /// In the book: [PlaceTHING](https://sugarplumproject.github.io/macos-internals/reference/page.html#placething).
    #[derive(Copy, Eq)]
    PlaceThing = 6 -> PlaceThingReply
    ports {
        /// Where to. *(recorded)*
        ///
        /// At 32, a port descriptor (`MOVE_SEND`).
        port: MoveSend,
    }
    body {
        /// Where it is.
        ///
        /// - `frame.left`: the frame's left. *(recorded)* At 36, an `i32`. It is the first field of `frame` at 36, a
        ///   [`Frame`](https://sugarplumproject.github.io/macos-internals/reference/types.html#frame): the frame. *(run)*
        ///   Seen: always `[1, 2, 3]`.
        /// - `frame.mode`: the frame's mode, a mode. *(recorded)* At 40, a `u32` ([`WireMode`](crate::WireMode)).
        place: Place,
        /// The frame's size. *(recorded)*
        ///
        /// At 44, a `u32`.
        size: u32,
        /// The state. *(recorded)* 1 is `ON`, 2 is `OFF`. Others have no name.
        ///
        /// At 40, a `u32`.
        state: u32,
        /// Two.
        ///
        /// - `one`: the one. *(recorded)* At 44, a `u32`.
        /// - `two`: the two. *(recorded)* At 48, a `u32`.
        both: [u32; 2],
    }
}
"""
REPLIES = """
reply! {
    /// The reply to [`GetThing`](crate::GetThing): `point`, `hue` and `mode`.
    ///
    /// - **Layout:** 48 bytes: a status of 0, then the fields.
    GetThingReply for GetThing, 48 bytes
    status body {
        /// A place.
        ///
        /// - `x`: Across. *(recorded)* At 32, an `i32`.
        /// - `y`: Down. *(inferred)* At 36, an `i32`.
        point: Point,
        /// Probably its color. *(inferred)*
        ///
        /// At 40, a `u32`.
        hue: WireMode,
        /// Not understood: a [mode](https://sugarplumproject.github.io/macos-internals/modes.html). *(recorded)* Ours.
        ///
        /// At 44, a `u32`.
        mode: WireMode,
    }
}

reply! {
    /// The reply to [`PlaceThing`](crate::PlaceThing): `old`, `new` and `id`.
    ///
    /// - **Layout:** 64 bytes, complex: the ports, then the other fields without a status.
    ///
    /// - `old`: the old one. *(recorded)* At 32, a port descriptor (`COPY_SEND`). Our server always sends
    ///   [`PortHandle::NULL`](sugarplum_models::PortHandle::NULL).
    PlaceThingReply for PlaceThing, 64 bytes
    fixed ports { NULL: CopySend }
    ports {
        /// The new one. *(recorded)*
        ///
        /// At 36, a port descriptor (`MOVE_SEND`).
        new: MoveSend,
    }
    body {
        /// The thing. *(recorded)*
        ///
        /// At 40, a `u32`.
        id: ThingId,
    }
}
"""
# The texts of what is written by hand.
TEXTS = {
    "crates/skylight-protocol/group/src/part/generated/ListThings.txt": """`ListThings` (7): lists [`PlaceThing`](crate::PlaceThing)'s things.

- **Client:** `SLSListThings`.
- **Request:** 40 bytes, to the connection port.
- **Reply:** [`ListThingsReply`](crate::ListThingsReply).
- **Samples:** none.

In the book: [ListThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#listthings).
""",
    "crates/skylight-protocol/group/src/part/generated/ListThingsReply.txt": """The reply to [`ListThings`](crate::ListThings): `things`.

- **Layout:** 40 to 80 bytes: a status of 0, then the fields.

# On the wire

- `things`: the things. *(recorded)* At 32, a `u32` ([`ThingId`](sugarplum_models::ThingId)).
""",
    "crates/models/src/generated/EventType.txt": """A type. *(recorded)*

- **On the wire:** a `u32`.

# Values

- Any other: not sent. *(binary)*

In the book: [EventType](https://sugarplumproject.github.io/macos-internals/reference/types.html#eventtype).
""",
    "crates/models/src/generated/ThingId.txt": """Names a thing. *(recorded)*

- **Apple's name:** `CGThing` *(public)*, in Thing.h.
- **On the wire:** a `u32`.

# Lifetime

- **Made by:** [`GetThing`](https://sugarplumproject.github.io/macos-internals/reference/page.html#getthing).
- **Ends with:** The end. *(binary)*

# Rules for the server

- The server MUST keep it. It is asked for. *(public)*

# Not known

- Its color.

# Used by

`GetThing`, `SetThings`, `CopyThings`, `PlaceTHING` and `ListThings`.

In the book: [ThingId](https://sugarplumproject.github.io/macos-internals/reference/types.html#thingid).
""",
    "crates/skylight-protocol/group/src/generated/WireMode.txt": """What is on. *(recorded)*

- **Apple's name:** `Mode` in a header from the community, Mode.h.
- **On the wire:** a `u32`.

A mode is two words.

- **Sent by:** both sides.

# A mode

Two words.

- `word`: a word. *(recorded)* At 0, a `u32` (big-endian). Seen: 3.
- `rest`: the rest. *(recorded)* After the field before it, repeated: see “Each bit”. Often none.

# Each bit

- `bit`: the bit. *(recorded)* Bits 0 to 3.
  - 1: On. *(run)*

# Example

One mode, recorded in `one-1`.

- Bytes: `00000003`.
- Values: `word` = `3`.

# What Big Sur does

- It is short. *(recorded)*

# Bits

- Bit 1, `ON` (`kOn`): on. *(recorded)*
- Bit 2: not understood: Off. *(run)*

# Used by

[`GetThing`](crate::GetThing) and [`PlaceThing`](crate::PlaceThing).

In the book: [Mode](https://sugarplumproject.github.io/macos-internals/reference/types.html#mode) and
[Mode](https://sugarplumproject.github.io/macos-internals/reference/formats/modes.html#mode).
""",
    "crates/models/src/generated/Two.txt": """A type. *(recorded)*

- **On the wire:** 8 bytes.

# Fields

- `high`: the high. *(recorded)* At 0, a `u32`.
- `low`: the low. *(recorded)* At 4, a `u32`.

# Used by

`SetThings`.

In the book: [Pair](https://sugarplumproject.github.io/macos-internals/reference/types.html#pair).
""",
    "crates/skylight-protocol/connection/src/generated/EventRecord.txt": """An event.

- **Sent by:** WindowServer.

# Every event

- `format`: the format. *(recorded)* At 0, a `u32`.

# Mouse

- [`FieldId::TYPE`](crate::event_stream::FieldId::TYPE): field 9.
- [`FieldId::THREE`](crate::event_stream::FieldId::THREE): field 3.

# Others

- [`FieldId::TEXT`](crate::event_stream::FieldId::TEXT): field 5.
- [`FieldId::BLOB`](crate::event_stream::FieldId::BLOB): field 6.
- [`FieldId::PLACE`](crate::event_stream::FieldId::PLACE): field 7.
- [`FieldId::PHASE`](crate::event_stream::FieldId::PHASE): field 8.

# Example

One event, made up.

- Bytes: `00000003 0a0b`.
- Values: `format` = `3`, `TYPE` = `20`, `BLOB` = `0a0b0c0d 0e`, `PLACE` = `[1, 2]`.

In the book: [Event](https://sugarplumproject.github.io/macos-internals/reference/formats/events.html#event).
""",
}
EVENT_FIELDS = """
pub use super::FieldId;

impl FieldId {
    /// Not understood. *(recorded)*
    ///
    /// Field 3, 15 `i32`, in mouse events. Seen: 0 or 1. Apple calls it `it`.
    pub const THREE: Self = Self(3);
    /// Text. *(inferred)*
    ///
    /// Field 5, a list of `u32`, in key and scroll events.
    pub const TEXT: Self = Self(5);
    /// Bytes. *(binary)* Ours.
    ///
    /// Field 6, bytes, in posted events.
    pub const BLOB: Self = Self(6);
    /// Where. *(run)*
    ///
    /// Field 7, two `f32`, in events of types 1 and 2.
    pub const PLACE: Self = Self(7);
    /// The phase. *(public)* Field 8, one `u64`, in every event.
    ///
    /// - 0: No phase. *(recorded)*
    /// - 1: Began. *(public)*
    ///
    /// Seen: 0.
    pub const PHASE: Self = Self(8);
    /// See [`EventType`](sugarplum_models::EventType) and [`ThingId`](sugarplum_models::ThingId). *(recorded)*
    ///
    /// Field 9, one [`EventType`](sugarplum_models::EventType) (`u32`), in mouse events.
    pub const TYPE: Self = Self(9);
}
"""
EVENT_SHAPES = """
    (FieldId::THREE, Wire::Int, Some(15)),
    (FieldId::TEXT, Wire::Int, None),
    (FieldId::BLOB, Wire::Bytes, None),
    (FieldId::PLACE, Wire::Float, Some(2)),
    (FieldId::PHASE, Wire::Wide, Some(1)),
    (FieldId::TYPE, Wire::Int, Some(1)),
];
"""
EVENT_TYPES = """
pub use super::EventType;

impl EventType {
    /// None (`kNull`). It is `0`. *(public)*
    pub const NULL: Self = Self(0);
    /// Gone. *(recorded)*
    pub const GONE: Self = Self(20);
}
"""
