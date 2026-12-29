// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

newtype! {
    /// A type. *(recorded)*
    ///
    /// - **On the wire:** a `u32`.
    ///
    /// # Other values
    ///
    /// - Any other: not sent. *(binary)*
    ///
    /// In the book: [EventType](https://sugarplumproject.github.io/macos-internals/reference/types.html#eventtype).
    EventType(u32)
}

impl EventType {
    /// None (`kNull`). It is `0`. *(public)*
    pub const NULL: Self = Self(0);
    /// Gone. *(recorded)*
    pub const GONE: Self = Self(20);
}
