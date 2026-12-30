//! The requests about the menu bar.

mod impls;

use super::{MenuBar, MenuBarAttributes};
use crate::_generated::doc;

pub use crate::_generated::requests::*;

#[doc = doc!(SetMenuBars)]
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}
