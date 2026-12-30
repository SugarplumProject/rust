// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use sugarplum_skylight_protocol_base::{structure};

structure! {
    /// Two numbers. *(recorded)*
    ///
    /// - **On the wire:** 8 bytes.
    ///
    /// # Used by
    ///
    /// `SetThings`.
    ///
    /// In the book: [Pair](https://sugarplumproject.github.io/macos-internals/reference/types.html#pair).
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
