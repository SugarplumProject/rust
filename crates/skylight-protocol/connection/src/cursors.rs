//! Cursors: the names they are registered by, their images, and showing and hiding them.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::{newtype, wire};

pub use replies::*;
pub use requests::*;

include!(concat!(env!("OUT_DIR"), "/generated/CursorSeed.rs"));

wire!(newtype Field: CursorSeed);

/// One drawing of a cursor, among the pixels of a [`RegisterCursorImages`]. A cursor has one for each scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorImage {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels, of all frames together.
    pub height: u32,
    /// Its first pixel.
    pub first: u32,
    /// How many pixels it has: the width times the height in every sample. The server does not read it.
    pub count: u32,
}

impl CursorImage {
    /// Whether the image lies inside `pixels` pixels.
    const fn fits(self, pixels: usize) -> bool {
        let end = (self.width as u64 * self.height as u64).checked_add(self.first as u64);
        matches!(end, Some(end) if end <= pixels as u64)
    }
}

impl From<[u32; 4]> for CursorImage {
    fn from([width, height, first, count]: [u32; 4]) -> Self {
        Self {
            width,
            height,
            first,
            count,
        }
    }
}

impl From<CursorImage> for [u32; 4] {
    fn from(image: CursorImage) -> Self {
        [image.width, image.height, image.first, image.count]
    }
}

#[cfg(test)]
mod tests;
