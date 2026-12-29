// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

pub use super::EventType;

impl EventType {
    /// None (`kNull`). It is `0`. *(public)*
    pub const NULL: Self = Self(0);
    /// Gone. *(recorded)*
    pub const GONE: Self = Self(20);
}
