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

/// `SetMenuBars` (29490): the app's menu bars.
///
/// - **Client:** `SLSSetMenuBars`.
/// - **Request:** 112 bytes, complex: one out-of-line array of 116-byte bars, then the NDR record, the number of bars
///   and the attributes.
/// - **Reply:** none.
/// - **Samples:** 42, of which 32 have the array of bars.
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars: one in every sample.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}
