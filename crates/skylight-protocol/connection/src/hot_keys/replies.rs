//! The replies to the requests about hot keys.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/hot_keys/replies/generated.rs"));
}
mod impls;

use sugarplum_models::SymbolicHotKey;

use super::{HotKeyRepresentation, KeyEquivalent};

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/hot_keys/generated/GetSymbolicHotKeyRepresentationReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyRepresentationReply {
    /// The hot key asked about.
    pub hot_key: SymbolicHotKey,
    /// Its representation.
    pub representation: HotKeyRepresentation,
}

/// What [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates) answers for one hot key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyState {
    /// The key it is pressed with.
    pub key: KeyEquivalent,
    /// Whether it is enabled.
    pub enabled: bool,
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/hot_keys/generated/GetSymbolicHotKeyValuesAndStatesReply.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyValuesAndStatesReply {
    /// The hot keys asked about, in the order of the request.
    pub hot_keys: Vec<HotKeyState>,
}
