//! The requests about making and releasing windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/lifetime/requests/generated.rs"));
}
mod impls;

use sugarplum_models::{BackingType, WindowTags};
use sugarplum_skylight_protocol_base::formats::region::{Region, Unestablished};

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/lifetime/generated/CreateWindow.txt"))]
/// `meta/tests/stub_errors.rs` has a request for each error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateWindow {
    /// The backing type.
    pub backing: BackingType,
    /// The initial shape. It is in points on the desktop, which the type does not say yet.
    pub shape: Region<Unestablished>,
    /// Not understood.
    pub flags: u32,
    /// The initial tags. Only the low 64 are sent.
    pub tags: WindowTags,
    /// Not understood.
    pub extra: u32,
}
