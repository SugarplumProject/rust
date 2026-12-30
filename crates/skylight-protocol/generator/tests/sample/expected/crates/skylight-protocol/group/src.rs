// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

pub(crate) mod part;

/// The documentation of a type that is written by hand, by its name.
macro_rules! text {
    (DrawThing) => {
        r##"`DrawThing` (8): draws a thing.

- **Request:** 40 to 104 bytes, to the connection port.
- **Reply:** a status (36 bytes).
- **Samples:** none, because nobody has counted them.

# On the wire

- `mask`: the bits. *(recorded)* At 36, bytes. `mask_size` at 32, a `u32`: the mask size. *(recorded)*
- `mode`: Its mode, as `ON`. *(recorded)* At 36 plus `mask_size` padded to 4, a `u32`
  ([`State`](https://sugarplumproject.github.io/macos-internals/reference/find.html#State)).

# Example

A mask, recorded in `one-1`.

- Request: `mask` = `01020304 05060708`, `mode` = `0x1`.

```text
request  00120000 30000000 00000000 00000000 00000000 08000000 00000000 01000000
         08000000 01020304 05060708 01000000
reply    00120000 24000000 00000000 00000000 00000000 6c000000 00000000 01000000
         00000000
```

In the book: [DrawThing](https://sugarplumproject.github.io/macos-internals/reference/find.html#DrawThing).
"##
    };
    (WireMode) => {
        r##"What is on. *(recorded)*

- **Apple's name:** `Mode` in a header from the community, Mode.h.
- **On the wire:** a `u32`.

A mode is two words.

- **Sent by:** both sides.

# A mode

Two words.

- `word`: a word. *(recorded)* At 0, a `u32` (big-endian). Seen: 3.
- `rest`: the rest. *(recorded)* At 4, repeated: see “Each bit”. Often none.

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

[`GetThing`](crate::GetThing) and [`PlaceTHING`](crate::PlaceTHING).

In the book: [Mode](https://sugarplumproject.github.io/macos-internals/reference/find.html#Mode) and
[Mode](https://sugarplumproject.github.io/macos-internals/reference/find.html#format:mode).
"##
    };
}
pub(crate) use text as doc;
