//! The replies to the requests about the menu bar.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod helpers;
mod impls;

use sugarplum_models::DesktopRect;

pub use generated::*;
pub use helpers::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/GetRevealedMenuBarBoundsReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetRevealedMenuBarBoundsReply {
    /// The bar, or `None` (`CGRectNull`, whose origin is infinite and whose size is 0).
    pub bounds: Option<DesktopRect>,
}
