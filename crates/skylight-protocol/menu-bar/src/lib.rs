//! The routines about the menu bar: `SetMenuBars`, with which an app tells the server about its own, and the questions about
//! the bar and the display it is active on.
//!
//! The layout of `SetMenuBars` is from the disassembly of the client's `SLSSetMenuBars` and the server's stub in SkyLight
//! 20G1443, and agrees with the 42 samples of the Big Sur recordings, 32 of which have the array of bars. The other layouts
//! are from the server's stubs and agree with the recordings.
//!
//! `GetRevealedMenuBarBounds` and `SetActiveMenuBarDisplayIdentifier` are only in a fifth recording, `goal27-mig-menu3`, in
//! which Calculator's View menu is opened three times: their samples are from there.

#![forbid(unsafe_code)]

mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated.rs"));
}
mod menu_bar {
    include!(concat!(env!("OUT_DIR"), "/generated/MenuBar.rs"));
}
mod raw;
mod replies;
mod requests;

use color::{AlphaColor, Srgb};
use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::{newtype, wire};

pub use generated::*;
pub use menu_bar::*;
pub use replies::*;
pub use requests::*;

/// The attributes of [`SetMenuBars`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuBarAttributes {
    /// `menuBarFullScreenFillWindow`, [`WindowId::NONE`] if absent.
    pub full_screen_fill_window: WindowId,
    /// `menuBarFullScreenAppleWindow`, [`WindowId::NONE`] if absent.
    pub full_screen_apple_window: WindowId,
    /// `menuBarFilter`, as sent; 0 for none. What the other numbers name is not understood.
    pub filter: u32,
    /// `menuBarActiveMaterial`, as sent; -1 for none. What the other numbers name is not understood.
    pub active_material: i32,
    /// `menuBarInactiveMaterial`, as sent; -1 for none. What the other numbers name is not understood.
    pub inactive_material: i32,
    /// `menuBarTitleMaterial`, as sent; -1 for none. What the other numbers name is not understood.
    pub title_material: i32,
    /// `menuBarTitleMaterialTintColor`, all 0 if the app gave no color.
    pub title_tint: AlphaColor<Srgb>,
    /// `kSLSMenuBarHasHiddenUserspaceBarKey`.
    pub has_hidden_bar: bool,
    /// `menuBarRTL`.
    pub right_to_left: bool,
    /// `kSLSMenuBarIncreasedContrast`.
    pub increased_contrast: bool,
    /// `kSLSMenuBarReduceTransparency`.
    pub reduce_transparency: bool,
}

include!(concat!(env!("OUT_DIR"), "/generated/MenuBarMaterial.rs"));

wire!(newtype Field: MenuBarMaterial);

#[cfg(test)]
mod tests;
