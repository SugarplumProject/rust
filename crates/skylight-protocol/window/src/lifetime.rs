//! Making and releasing windows.

mod requests;

pub use crate::_generated::lifetime::replies::*;
pub use requests::*;

/// The size of the window state page `CreateWindow`'s reply names.
pub const WINDOW_STATE_PAGE_SIZE: u32 = 0x28;
