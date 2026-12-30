// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::id::{newtype};

newtype! {
    /// Names a thing. *(recorded)*
    ///
    /// - **Apple's name:** `CGThing` *(public)*, in Thing.h.
    /// - **On the wire:** a `u32`.
    ///
    /// # Lifetime
    ///
    /// - **Made by:** [`GetThing`](https://sugarplumproject.github.io/macos-internals/reference/find.html#GetThing).
    /// - **Ends with:** The end. *(binary)*
    ///
    /// # Rules for the server
    ///
    /// - The server MUST keep it. It is asked for. *(public)*
    ///
    /// # Not known
    ///
    /// - Its color.
    ///
    /// # Used by
    ///
    /// `CopyThings`, `GetThing`, `ListThings`, `MoveThing`, `PlaceTHING` and `SetThings`.
    ///
    /// In the book: [ThingId](https://sugarplumproject.github.io/macos-internals/reference/find.html#ThingId).
    ///
    /// Ours.
    ThingId(u32)
}
