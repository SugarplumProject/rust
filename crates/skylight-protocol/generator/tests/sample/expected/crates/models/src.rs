// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use sugarplum_skylight_protocol_base::{structure};

pub(crate) mod event;
pub(crate) mod id;

structure! {
    /// Two numbers. *(recorded)*
    ///
    /// - **On the wire:** 8 bytes.
    ///
    /// # Used by
    ///
    /// `SetThings`.
    ///
    /// In the book: [Pair](https://sugarplumproject.github.io/macos-internals/reference/find.html#Pair).
    #[derive(Eq)]
    Two {
        /// The high. *(recorded)*
        ///
        /// At 0, a `u32`.
        high: u32,
        /// The low. *(recorded)*
        ///
        /// At 4, a `u32`.
        low: u32,
    }
}

bitflags::bitflags! {
    /// The sides of a thing. *(recorded)*
    ///
    /// - **On the wire:** a `u64`.
    ///
    /// # Other bits
    ///
    /// - Bit 40: not understood: another. *(binary)*
    ///
    /// In the book: [Sides](https://sugarplumproject.github.io/macos-internals/reference/find.html#Sides).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Sides: u64 {
        /// The left one (`kLeft`). *(public)*
        const LEFT = 1 << 0;
    }
}

/// The documentation of a type that is written by hand, by its name.
macro_rules! text {
    (Dot) => {
        r##"Dots on a screen. *(recorded)*

- **On the wire:** the number that is with it in each field.

# Used by

`MoveThing`.

In the book: [Dots](https://sugarplumproject.github.io/macos-internals/reference/find.html#Dots).
"##
    };
    (Box) => {
        r##"Where a thing is. *(recorded)*

- **Apple's name:** `Frame` *(binary)*, in SkyLight.
- **On the wire:** 12 bytes.

# Fields

- `left`: the left. *(recorded)* At 0, an `i32`.
- `mode`: the mode. *(recorded)* At 4, a `u32`
  ([`Mode`](https://sugarplumproject.github.io/macos-internals/reference/find.html#Mode)).
- `size`: the size. *(recorded)* At 8, a `u32`.

# Used by

`PlaceTHING`.

In the book: [Frame](https://sugarplumproject.github.io/macos-internals/reference/find.html#Frame).
"##
    };
    (Gap) => {
        r##"Steps from one thing to the next. *(recorded)*

- **On the wire:** the number that is with it in each field.

# Used by

`MoveThing`.

In the book: [Steps](https://sugarplumproject.github.io/macos-internals/reference/find.html#Steps).
"##
    };
}
pub(crate) use text as doc;
