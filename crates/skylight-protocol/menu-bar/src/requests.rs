//! The requests about the menu bar, and the enum that decodes them.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use sugarplum_skylight_protocol_base::calls;

use super::{MenuBar, MenuBarAttributes};

pub use generated::*;

calls! {
    /// A decoded routine about the menu bar.
    MenuBarCall -> MenuBarReply {
        MenuBars(SetMenuBars),
        InterruptMenuBar(InterruptMenuBarReveal),
        AutohideEnabled(GetMenuBarAutohideEnabled),
        MenuBarBounds(GetRevealedMenuBarBounds),
        ActiveMenuBarDisplay(SetActiveMenuBarDisplayIdentifier),
        MenuBarDisplay(CopyActiveMenuBarDisplayIdentifier),
        MenuBarExists(MenuBarExists),
        UsesRtlLayout(GetMenuBarUsesRTLLayoutOnDisplayLegacy),
    }
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/SetMenuBars.txt"))]
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}
