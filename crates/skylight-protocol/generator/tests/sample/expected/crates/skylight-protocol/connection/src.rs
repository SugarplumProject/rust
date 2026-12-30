// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

pub(crate) mod event_stream;

/// The documentation of a type that is written by hand, by its name.
macro_rules! text {
    (EventRecord) => {
        r##"An event. *(recorded)*

- **Sent by:** WindowServer.

# Every event

- `format`: the format. *(recorded)* At 0, a `u32` (big-endian).
- `fields`: All fields. *(recorded)* At 4, bytes.

# Mouse

- [`FieldId::TYPE`](crate::event_stream::FieldId::TYPE): field 9.
- [`FieldId::UNKNOWN_3`](crate::event_stream::FieldId::UNKNOWN_3): field 3.

# Others

- [`FieldId::TEXT`](crate::event_stream::FieldId::TEXT): field 5.
- [`FieldId::BLOB`](crate::event_stream::FieldId::BLOB): field 6.
- [`FieldId::PLACE`](crate::event_stream::FieldId::PLACE): field 7.
- [`FieldId::PHASE`](crate::event_stream::FieldId::PHASE): field 8.

# Example

One event, recorded in `one-1`.

- Bytes: `00000003 09400100 14000000 07c00200 3f800000 40000000 06100500 0a0b0c0d 0e`.
- Values: `format` = `3`, `TYPE` = `20`, `PLACE` = `[1, 2]`, `BLOB` = `0a0b0c0d 0e`.

In the book: [Event](https://sugarplumproject.github.io/macos-internals/reference/find.html#format:event).
"##
    };
}
pub(crate) use text as doc;
