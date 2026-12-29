//! The pixels of a window.

use std::borrow::Cow;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::display::BYTES_PER_PIXEL;
use crate::geometry::{PixelSize, Stride};

/// [`BYTES_PER_PIXEL`], to index a buffer with.
const PIXEL: usize = BYTES_PER_PIXEL as usize;

/// One frame of window pixels, borrowed from the buffer that holds it: premultiplied BGRA (Wayland's ARGB8888), the top
/// row first. A row may be followed by padding, which no method returns.
#[derive(Clone, Copy)]
pub struct Bitmap<'a> {
    /// `stride` bytes for each row, and nothing after the last.
    bytes: &'a [u8],
    size: PixelSize,
    stride: Stride,
}

impl<'a> Bitmap<'a> {
    /// The frame of `size` pixels at the start of `bytes`, which may be longer. `None` if the size is empty, a row of
    /// pixels does not fit in `stride`, or `bytes` does not hold every row.
    #[must_use]
    pub fn new(bytes: &'a [u8], size: PixelSize, stride: Stride) -> Option<Self> {
        // Not `Stride::packed`, which saturates.
        let row = (size.width as usize).checked_mul(PIXEL)?;
        if size.is_empty() || stride.bytes() < row {
            return None;
        }
        let len = stride.bytes().checked_mul(size.height as usize)?;
        Some(Self {
            bytes: bytes.get(..len)?,
            size,
            stride,
        })
    }

    /// The bytes of one row's pixels.
    const fn row_bytes(self) -> usize {
        self.size.width as usize * PIXEL
    }

    /// The pixels of row `y`, or `None` below the last row.
    #[must_use]
    pub fn row(self, y: usize) -> Option<&'a [u8]> {
        self.bytes
            .chunks_exact(self.stride.bytes())
            .nth(y)
            .map(|row| &row[..self.row_bytes()])
    }

    /// The alpha of the pixel at column `x` of row `y`, or `None` outside the frame.
    #[must_use]
    pub fn alpha(self, x: usize, y: usize) -> Option<u8> {
        let (pixels, _) = self.row(y)?.as_chunks::<PIXEL>();
        pixels.get(x).map(|&[_, _, _, alpha]| alpha)
    }

    /// The pixels with no padding between the rows, copied only if there is some.
    #[must_use]
    pub fn packed(self) -> Cow<'a, [u8]> {
        let row = self.row_bytes();
        if self.stride.bytes() == row {
            return Cow::Borrowed(self.bytes);
        }
        let mut packed = Vec::with_capacity(row * self.size.height as usize);
        for line in self.bytes.chunks_exact(self.stride.bytes()) {
            packed.extend_from_slice(&line[..row]);
        }
        Cow::Owned(packed)
    }
}

/// Whole rows of a window's pixels, one after the other: what changed from one frame to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rows {
    /// The first one, counted from the top.
    pub first: u32,
    /// How many there are.
    pub count: u32,
}

impl Rows {
    /// No rows.
    pub const NONE: Self = Self { first: 0, count: 0 };

    /// Every row of a frame of `size` pixels.
    #[must_use]
    pub const fn all(size: PixelSize) -> Self {
        Self {
            first: 0,
            count: size.height,
        }
    }

    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.count == 0
    }

    /// The row after the last one. It can be past the largest `u32` if the rows are what another process said.
    #[must_use]
    pub const fn end(self) -> u64 {
        self.first as u64 + self.count as u64
    }

    /// Whether there are any and a frame of `size` pixels has them all.
    #[must_use]
    pub const fn fit(self, size: PixelSize) -> bool {
        !self.is_empty() && self.end() <= size.height as u64
    }

    /// The smallest span that has these rows and `other`, with the rows between them.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let first = self.first.min(other.first);
        let count = self.end().max(other.end()) - u64::from(first);
        Self {
            first,
            count: u32::try_from(count).unwrap_or(u32::MAX),
        }
    }

    /// Where the rows are in a buffer with `stride` bytes for each row.
    #[must_use]
    pub const fn bytes(self, stride: Stride) -> Range<usize> {
        let start = (self.first as usize).saturating_mul(stride.bytes());
        start..(self.end() as usize).saturating_mul(stride.bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rows(first: u32, count: u32) -> Rows {
        Rows { first, count }
    }

    #[test]
    fn the_union_of_rows_has_both_and_what_is_between_them() {
        for (a, b, both) in [
            (rows(2, 3), rows(8, 1), rows(2, 7)),
            (rows(2, 7), rows(3, 1), rows(2, 7)),
            (rows(2, 3), rows(4, 3), rows(2, 5)),
            // No rows add nothing, wherever they are.
            (rows(5, 2), rows(90, 0), rows(5, 2)),
            (Rows::NONE, Rows::NONE, Rows::NONE),
        ] {
            assert_eq!((a.union(b), b.union(a)), (both, both), "{a:?} {b:?}");
        }
    }

    #[test]
    fn rows_fit_only_a_frame_that_has_them_all() {
        let size = PixelSize::new(3, 10);
        assert!(Rows::all(size).fit(size) && rows(9, 1).fit(size));
        for outside in [
            rows(9, 2),
            rows(10, 1),
            rows(0, 0),
            rows(0, 11),
            rows(u32::MAX, u32::MAX),
        ] {
            assert!(!outside.fit(size), "{outside:?}");
        }
        assert_eq!(rows(2, 3).bytes(Stride(12)), 24..60);
    }

    /// Two rows of one pixel, each with four bytes of padding.
    const PADDED: [u8; 16] = [1, 2, 3, 4, 90, 91, 92, 93, 5, 6, 7, 8, 94, 95, 96, 97];
    const SIZE: PixelSize = PixelSize::new(1, 2);

    #[test]
    fn padding_is_never_returned() {
        let bitmap = Bitmap::new(&PADDED, SIZE, Stride(8)).unwrap();
        assert_eq!(bitmap.row(0), Some(&[1, 2, 3, 4][..]));
        assert_eq!(bitmap.row(1), Some(&[5, 6, 7, 8][..]));
        assert_eq!((bitmap.alpha(0, 0), bitmap.alpha(0, 1)), (Some(4), Some(8)));
        assert_eq!(bitmap.alpha(1, 0), None, "the padding is not a pixel");
        assert_eq!(bitmap.packed().as_ref(), &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(matches!(bitmap.packed(), Cow::Owned(_)));
    }

    #[test]
    fn rows_without_padding_are_borrowed() {
        let bitmap = Bitmap::new(&PADDED, PixelSize::new(2, 2), Stride(8)).unwrap();
        assert!(matches!(bitmap.packed(), Cow::Borrowed(bytes) if bytes == PADDED));
        assert_eq!(bitmap.alpha(1, 1), Some(97));
    }

    #[test]
    fn a_buffer_may_be_longer_than_the_frame() {
        // A mapping is as long as its file. What follows the frame is not part of it.
        let bitmap = Bitmap::new(&PADDED, SIZE, Stride(4)).unwrap();
        assert!(matches!(bitmap.packed(), Cow::Borrowed(bytes) if bytes == &PADDED[..8]));
        assert_eq!(bitmap.row(2), None);
    }

    #[test]
    fn nothing_outside_the_frame_is_a_pixel() {
        let bitmap = Bitmap::new(&PADDED, PixelSize::new(2, 2), Stride(8)).unwrap();
        for (x, y) in [(2, 0), (0, 2), (usize::MAX, 0), (0, usize::MAX)] {
            assert_eq!(bitmap.alpha(x, y), None, "{x}, {y}");
        }
        assert_eq!((bitmap.row(2), bitmap.row(usize::MAX)), (None, None));
    }

    #[test]
    fn a_frame_the_bytes_do_not_hold_is_refused() {
        let refused = |bytes, size, stride| Bitmap::new(bytes, size, Stride(stride)).is_none();
        assert!(!refused(&PADDED[..], SIZE, 8));
        assert!(refused(&PADDED[..15], SIZE, 8), "one byte short");
        assert!(refused(&[], SIZE, 8), "no bytes");
        assert!(refused(&PADDED, SIZE, 3), "a row does not fit the stride");
        assert!(refused(&PADDED, SIZE, 0), "no stride");
        assert!(refused(&PADDED, PixelSize::new(0, 2), 8), "no width");
        assert!(refused(&PADDED, PixelSize::new(1, 0), 8), "no height");
        // A row of 2^30 pixels is 2^32 bytes: more than any stride, also the one `Stride::packed` saturates to.
        let wide = PixelSize::new(1 << 30, 1);
        assert!(refused(&PADDED, wide, u32::MAX));
        assert!(refused(&PADDED, wide, Stride::packed(1 << 30).0));
    }
}
