// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

bitflags::bitflags! {
    /// The sides of a thing. *(recorded)*
    ///
    /// - **On the wire:** a `u64`.
    ///
    /// # Other bits
    ///
    /// - Bit 40: not understood: another. *(binary)*
    ///
    /// In the book: [Sides](https://sugarplumproject.github.io/macos-internals/reference/types.html#sides).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Sides: u64 {
        /// The left one (`kLeft`). *(public)*
        const LEFT = 1 << 0;
    }
}
