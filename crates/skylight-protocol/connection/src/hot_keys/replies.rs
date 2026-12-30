//! The replies to the requests about hot keys.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/hot_keys/replies/generated.rs"));
}
mod impls;

use super::KeyEquivalent;

pub use generated::*;

/// What [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates) answers for one hot key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyState {
    /// The key it is pressed with.
    pub key: KeyEquivalent,
    /// Whether it is enabled.
    pub enabled: bool,
}
