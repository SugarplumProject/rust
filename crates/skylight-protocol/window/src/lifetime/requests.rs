//! The requests about making and releasing windows.

mod impls;

use sugarplum_models::{BackingType, Desktop, WindowTags};
use sugarplum_skylight_protocol_base::formats::region::Region;

use crate::_generated::doc;

pub use crate::_generated::lifetime::requests::*;

#[doc = doc!(CreateWindow)]
/// `meta/tests/stub_errors.rs` has a request for each error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateWindow {
    /// The backing type.
    pub backing: BackingType,
    /// The initial shape, on the desktop.
    pub shape: Region<Desktop>,
    /// Not understood.
    pub flags: u32,
    /// The initial tags. Only the low 64 are sent.
    pub tags: WindowTags,
    /// Not understood.
    pub unknown_72: u32,
}
