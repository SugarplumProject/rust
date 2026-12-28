//! The replies to the questions about the menu bar's status items.

mod helpers;
mod impls;

use euclid::Length;
use sugarplum_models::Desktop;

pub use helpers::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/PreferredPositionReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreferredPositionReply {
    /// How far from the right end of the bar the item wants to be, or `None` (`f32::MAX`) if it did not say.
    pub position: Option<Length<f32, Desktop>>,
}
