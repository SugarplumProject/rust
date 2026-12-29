//! Window pixel storage: a private drawing buffer ([`Pixels`]), and the memory shared with WindowServer that its frames are
//! copied to ([`SharedPixels`]).

use memmap2::{MmapOptions, MmapRaw};
use std::cell::UnsafeCell;
use std::fs::File;
use std::hash::Hasher;
use std::io;
use std::ops::Range;
use std::os::fd::OwnedFd;

use sugarplum_models::{RowBytes, Rows};

/// Pixels that CoreGraphics draws into, in memory of this process. [`SharedPixels::copy_from`] copies them to WindowServer's.
///
/// Reads and writes of the pixels are synchronized by the caller: the render
/// path and the bitmap context's AppKit owner. No pixel reference escapes.
pub struct Pixels {
    _draw: Box<[UnsafeCell<u32>]>,
    address: *mut u8,
    bytes: usize,
}

// SAFETY: the allocation is stable and owned by this value.
unsafe impl Send for Pixels {}
// SAFETY: the caller synchronizes pixel access, as the type documents.
unsafe impl Sync for Pixels {}

impl Pixels {
    /// Zeroed pixels of `bytes` length, rounded up to whole 32-bit words.
    pub fn new(bytes: usize) -> Self {
        let bytes = bytes.next_multiple_of(4);
        let draw: Box<[_]> = (0..bytes / 4).map(|_| UnsafeCell::new(0u32)).collect();
        let address = draw.as_ptr().cast_mut().cast();
        Self {
            _draw: draw,
            address,
            bytes,
        }
    }

    /// The length of the drawing buffer in bytes.
    pub const fn len(&self) -> usize {
        self.bytes
    }

    /// Whether the buffer has no bytes.
    pub const fn is_empty(&self) -> bool {
        self.bytes == 0
    }

    pub(crate) const fn address(&self) -> *mut u8 {
        self.address
    }

    /// Zero the drawing buffer.
    pub const fn clear(&self) {
        // SAFETY: the buffer is `bytes` long, and the caller's render lock
        // prevents overlapping work on it.
        unsafe { self.address.write_bytes(0, self.bytes) };
    }

    /// Set every byte of a range, for tests.
    ///
    /// # Panics
    /// If the buffer does not have them all.
    #[cfg(feature = "link-frameworks")]
    #[doc(hidden)]
    pub fn paint(&self, range: Range<usize>, byte: u8) {
        assert!(range.start <= range.end && range.end <= self.bytes);
        // SAFETY: the start is not past the end of the buffer.
        let start = unsafe { self.address.add(range.start) };
        // SAFETY: the buffer has the whole range, and the caller does nothing else with it now.
        unsafe { start.write_bytes(byte, range.len()) };
    }

    fn word(&self, index: usize) -> u32 {
        assert!(index < self.bytes / 4);
        // SAFETY: the index was checked, and the buffer is a `u32` allocation.
        let pointer = unsafe { self.address.cast::<u32>().add(index) };
        // SAFETY: the pointer is valid. The read is volatile because
        // CoreGraphics writes these bytes behind Rust's back.
        unsafe { pointer.read_volatile() }
    }

    /// Whether every pixel is zero.
    pub fn is_blank(&self) -> bool {
        (0..self.bytes / 4).all(|i| self.word(i) == 0)
    }

    /// Feed the drawing buffer to `hasher`, to tell one frame from the next without keeping it.
    pub fn hash_drawn(&self, hasher: &mut impl Hasher) {
        hasher.write(self.drawn());
    }

    const fn drawn(&self) -> &[u8] {
        // SAFETY: the buffer is `bytes` long and initialized, and the slice does
        // not outlive `self`. The caller does not draw while reading.
        unsafe { std::slice::from_raw_parts(self.address, self.bytes) }
    }

    /// A copy of what is drawn, for tests.
    #[cfg(any(test, feature = "link-frameworks"))]
    #[doc(hidden)]
    pub fn to_vec(&self) -> Vec<u8> {
        self.drawn().to_vec()
    }
}

/// Memory that WindowServer made for a window's frames, mapped for writing.
///
/// WindowServer reads it, at any time as far as this process can tell, so there is never a reference to it, only copies
/// through raw pointers. Whoever holds the value decides when it may be written to: writing takes it `&mut`.
pub struct SharedPixels {
    memory: MmapRaw,
}

impl SharedPixels {
    /// Map the first `bytes` bytes of a file, whose descriptor is closed.
    ///
    /// # Errors
    /// If the file is shorter than that, so that using the rest would be a `SIGBUS`, or cannot be mapped.
    pub fn map(descriptor: OwnedFd, bytes: usize) -> io::Result<Self> {
        let file = File::from(descriptor);
        if file.metadata()?.len() < bytes as u64 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let memory = MmapOptions::new().len(bytes).map_raw(&file)?;
        Ok(Self { memory })
    }

    /// The bytes in `range` of both this and `drawn`.
    ///
    /// # Panics
    /// If either does not have them all.
    fn both(&self, drawn: &Pixels, range: Range<usize>) -> (*mut u8, *const u8, usize) {
        let end = self.memory.len().min(drawn.len());
        assert!(
            range.start <= range.end && range.end <= end,
            "{range:?} is not in the {end} bytes of the frame"
        );
        // SAFETY: the start is not past the end of the mapping, as just checked.
        let shared = unsafe { self.memory.as_mut_ptr().add(range.start) };
        // SAFETY: nor past the end of the drawing buffer.
        let drawing = unsafe { drawn.address().add(range.start) };
        (shared, drawing, range.len())
    }

    /// Copy a range of bytes from the drawing buffer.
    ///
    /// # Panics
    /// If either does not have them all.
    pub fn copy_from(&mut self, drawn: &Pixels, range: Range<usize>) {
        let (shared, drawing, length) = self.both(drawn, range);
        // SAFETY: both have `length` bytes from there on. The drawing buffer is a heap allocation of this process, so the two
        // do not overlap, and the caller does not draw meanwhile. No one else writes to the mapping: this process has only
        // this one, borrowed `&mut`, and WindowServer's is read-only. If WindowServer reads it during the copy, it gets a mix
        // of old and new pixels of this window and nothing worse. WindowServer keeps the file from shrinking.
        unsafe { shared.copy_from_nonoverlapping(drawing, length) };
    }

    /// The rows, `stride` bytes each, from the first to the last that differ from the drawing buffer.
    ///
    /// # Panics
    /// If the drawing buffer has another size.
    pub fn changed_rows(&self, drawn: &Pixels, stride: RowBytes) -> Rows {
        assert_eq!(self.memory.len(), drawn.len(), "a frame of another size");
        let differs = |first: &u32| {
            let row = Rows {
                first: *first,
                count: 1,
            };
            let (shared, drawing, length) = self.both(drawn, row.bytes(stride));
            // SAFETY: both have `length` bytes from there on, and nobody writes to either now: the caller does not draw, and
            // only `copy_from` writes to the mapping, which it borrows `&mut`.
            unsafe { libc::memcmp(shared.cast(), drawing.cast(), length) != 0 }
        };
        let rows = (self.memory.len() / stride.bytes().max(1)) as u32;
        let Some(first) = (0..rows).find(differs) else {
            return Rows::NONE;
        };
        let last = (first..rows).rfind(differs).unwrap_or(first);
        Rows {
            first,
            count: last - first + 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A file of `bytes` zeros that has no name, and the memory in it.
    fn shared(bytes: usize) -> (File, SharedPixels) {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("sugarplum-shared-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut options = OpenOptions::new();
        let options = options.read(true).write(true).create_new(true);
        let file = options.open(&path).expect("a file");
        std::fs::remove_file(&path).expect("its name goes");
        file.set_len(bytes as u64).expect("its size");
        let descriptor = file.try_clone().expect("a descriptor").into();
        (file, SharedPixels::map(descriptor, bytes).expect("mapped"))
    }

    fn read(file: &File) -> Vec<u8> {
        use std::os::unix::fs::FileExt;
        let mut bytes = vec![0; file.metadata().expect("a size").len() as usize];
        file.read_exact_at(&mut bytes, 0).expect("read");
        bytes
    }

    #[test]
    fn only_the_range_is_copied_to_shared_memory() {
        let pixels = Pixels::new(16);
        fill(&pixels, 7);
        let (file, mut shared) = shared(16);
        shared.copy_from(&pixels, 4..12);
        let mut want = [0; 16];
        want[4..12].fill(7);
        assert_eq!(read(&file), want);
        shared.copy_from(&pixels, 16..16);
        assert_eq!(read(&file), want);
    }

    #[test]
    #[should_panic(expected = "is not in the 16 bytes")]
    fn a_range_outside_the_frame_is_never_copied() {
        let (_file, mut shared) = shared(16);
        shared.copy_from(&Pixels::new(16), 12..20);
    }

    #[test]
    fn the_changed_rows_are_those_from_the_first_to_the_last_that_differ() {
        let pixels = Pixels::new(40);
        let (_file, mut shared) = shared(40);
        let stride = RowBytes(8);
        let changed = |shared: &SharedPixels| {
            let rows = shared.changed_rows(&pixels, stride);
            (rows.first, rows.count)
        };
        assert_eq!(changed(&shared), (0, 0));
        // The last byte of row 1 and the first of row 3.
        for at in [15, 24] {
            // SAFETY: the byte is inside the buffer, which nothing else uses.
            let byte = unsafe { pixels.address().add(at) };
            // SAFETY: as above.
            unsafe { byte.write(1) };
        }
        assert_eq!(changed(&shared), (1, 3));
        shared.copy_from(&pixels, 8..16);
        assert_eq!(changed(&shared), (3, 1));
        shared.copy_from(&pixels, 24..32);
        assert_eq!(changed(&shared), (0, 0));
        fill(&pixels, 9);
        assert_eq!(changed(&shared), (0, 5));
    }

    #[test]
    fn a_file_that_is_too_short_is_not_mapped() {
        let (file, _) = shared(16);
        let error = SharedPixels::map(file.into(), 17).err().expect("an error");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    fn fill(pixels: &Pixels, byte: u8) {
        // SAFETY: the buffer is `len` bytes and the test has no other user.
        unsafe { pixels.address().write_bytes(byte, pixels.len()) };
    }

    #[test]
    fn a_cleared_drawing_is_blank_and_what_was_copied_stays() {
        let pixels = Pixels::new(16);
        let (file, mut shared) = shared(16);
        assert!(pixels.is_blank());
        fill(&pixels, 0x22);
        shared.copy_from(&pixels, 0..16);
        assert!(!pixels.is_blank());
        pixels.clear();
        assert!(pixels.is_blank());
        assert_eq!(read(&file), [0x22; 16]);
    }
}
