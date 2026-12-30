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

mod replies;
mod requests;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

use color::{AlphaColor, Srgb};
use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::wire;

pub use _generated::*;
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
    /// `menuBarActiveMaterial`, or `None` if absent.
    pub active_material: Option<MenuBarMaterial>,
    /// `menuBarInactiveMaterial`, or `None` if absent.
    pub inactive_material: Option<MenuBarMaterial>,
    /// `menuBarTitleMaterial`, or `None` if absent.
    pub title_material: Option<MenuBarMaterial>,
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

wire!(newtype Field: MenuBarMaterial);

#[cfg(test)]
mod tests {
    use sugarplum_models::{DesktopRect, DisplayUuid};
    use sugarplum_skylight_protocol_base::fields::WideBool;
    use sugarplum_skylight_protocol_base::message::Message;
    use sugarplum_skylight_protocol_base::routine::ReplyMessage;

    use super::*;

    /// The bytes of a simple reply after the NDR record.
    fn body(reply: &[u8]) -> &[u8] {
        &Message::parse(reply).unwrap().body[8..]
    }

    /// The body of a reply after the NDR record and the status, which is 0.
    fn values(reply: &[u8]) -> Vec<u8> {
        let body = Message::parse(reply).unwrap().body;
        assert_eq!(body[8..12], [0; 4]);
        body[12..].to_vec()
    }

    #[test]
    fn the_revealed_bar_is_four_unaligned_doubles() {
        let bar = DesktopRect::new(0, 0, 1280, 24);
        let reply = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply::from(Some(bar)));
        assert_eq!(reply.len(), 68);
        // The recorded words: 1280.0 is 0x40940000_00000000 and 24.0 is 0x40380000_00000000.
        let words = [0, 0, 0, 0, 0, 0x4094_0000, 0, 0x4038_0000_u32];
        assert_eq!(values(&reply), words.map(u32::to_le_bytes).concat());
        let none = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply::from(None));
        let words = [0, 0x7ff0_0000, 0, 0x7ff0_0000, 0, 0, 0, 0_u32];
        assert_eq!(values(&none), words.map(u32::to_le_bytes).concat());
    }

    #[test]
    fn the_menu_bar_exists_as_recorded() {
        let reply = ReplyMessage::encode(&MenuBarExistsReply {
            exists: WideBool(true),
        });
        assert_eq!(reply.len(), 40);
        assert_eq!(body(&reply), [0, 0, 0, 0, 1, 0, 0, 0]);
    }

    #[test]
    fn the_menu_bars_display_is_a_string_at_the_root() {
        let display = display_identifier(DisplayUuid::MAIN);
        assert_eq!(
            display.read().unwrap().as_string(),
            Some("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF")
        );
    }
}
