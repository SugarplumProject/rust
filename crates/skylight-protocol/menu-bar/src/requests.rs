//! The requests about the menu bar.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use super::{MenuBar, MenuBarAttributes};

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/SetMenuBars.txt"))]
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}
