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

/// What kind of app a process is, as LaunchServices has it (`_kLSApplicationTypeKey`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppType {
    /// `Foreground`: an ordinary app, which owns the menu bar while it is in front.
    Regular,
    /// `UIElement`: an app such as Dock, which can be in front but never owns the menu bar.
    UiElement,
    /// `BackgroundOnly`: an app without a user interface. It can't come to the front while another app is visible.
    BackgroundOnly,
    /// `BackgroundOnly` for now: an idle app that took itself out of the Dock, with the type that it had before kept as
    /// `LSApplicationTypeToRestore`. It gets that back when it comes to the front.
    Dormant,
}
