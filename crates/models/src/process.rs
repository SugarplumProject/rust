//! A process as Carbon and SkyLight name it.

use derive_more::{Debug, Display};
use serde::{Deserialize, Serialize};

use crate::_generated::doc;

pub use crate::_generated::process::*;

#[doc = doc!(ProcessSerialNumber)]
#[derive(
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Debug,
    Display,
    Serialize,
    Deserialize,
)]
#[debug("{high:#x}:{low:#x}")]
#[display("{high:#x}:{low:#x}")]
pub struct ProcessSerialNumber {
    /// `highLongOfPSN`.
    pub high: u32,
    /// `lowLongOfPSN`.
    pub low: u32,
}

impl ProcessSerialNumber {
    /// `kCurrentProcess`: the number a process uses for itself without having asked for its own.
    pub const CURRENT_PROCESS: Self = Self { high: 0, low: 2 };
}
