//! The requests about the shape of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/shape/requests/generated.rs"));
}
mod helpers;
mod impls;

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;

pub use generated::*;

/// `ShapeWindow` (29442): set a window's shape.
///
/// - **Request:** complex, two out-of-line regions: the window, two words, and the byte counts of the regions. The
///   first region is the shape in window coordinates.
/// - **Reply:** a status.
/// - **Samples:** 92. The shape starts at 0 0 in all (`0 0 326 215`, `0 0 232 321`, `0 0 1280 24`), and the window
///   keeps its origin. The second region is empty (size 0) in all. The two words are (5, 1) in 84 and (1, 0) in 8;
///   neither is understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeWindow {
    /// The window.
    pub wid: WindowId,
    /// The shape in window coordinates: it starts at 0 0 in every sample.
    pub shape: Region<WindowLocal>,
    /// Not understood: 1 or 5.
    pub mode: u32,
    /// Not understood: 0, or 1 once.
    pub flag: bool,
}

/// `SetWindowCornerMask` (29227): the mask that rounds a window's corners.
///
/// - **Request:** 104 bytes, complex, one out-of-line region that is the mask: the window, the region's byte count,
///   three more words and four doubles, carried as bytes.
/// - **Reply:** none.
/// - **Samples:** 16. The three words are `0x17`, `0x17`, `0xf` in 8, and the third is `0xf` in all. The doubles are
///   two pairs of equal values in 12, and all four differ in the other 4.
///
/// Stored as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowCornerMask {
    /// The window.
    pub wid: WindowId,
    /// The body after the byte count, as sent.
    pub parameters: Vec<u8>,
    /// The out-of-line mask.
    pub mask: Vec<u8>,
}
