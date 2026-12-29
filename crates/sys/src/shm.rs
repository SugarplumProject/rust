//! Window pixel storage: a private drawing buffer ([`Pixels`]), and the memory shared with WindowServer that its frames are
//! copied to ([`SharedPixels`]).

use memmap2::{MmapMut, MmapOptions, MmapRaw};
use std::cell::UnsafeCell;
use std::fs::{File, OpenOptions};
use std::hash::Hasher;
use std::io::{self, Write};
use std::ops::Range;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use sugarplum_models::{Rows, Stride};

static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Pixels that CoreGraphics draws into a private heap buffer while the
/// compositor reads the shared mapping. [`Pixels::publish`] copies one to the other.
///
/// Reads and writes of the pixels are synchronized by the caller: the render
/// path and the bitmap context's AppKit owner. No pixel reference escapes.
pub struct Pixels {
    _draw: Box<[UnsafeCell<u32>]>,
    shared: Option<UnsafeCell<MmapMut>>,
    address: *mut u8,
    bytes: usize,
}

// SAFETY: the allocation is stable and owned by this value.
unsafe impl Send for Pixels {}
// SAFETY: the caller synchronizes pixel access, as the type documents.
unsafe impl Sync for Pixels {}

impl Pixels {
    fn draw_buffer(bytes: usize) -> (Box<[UnsafeCell<u32>]>, *mut u8) {
        let draw: Box<[_]> = (0..bytes.div_ceil(4))
            .map(|_| UnsafeCell::new(0u32))
            .collect();
        let address = draw.as_ptr().cast_mut().cast();
        (draw, address)
    }

    /// Zeroed pixels of `bytes` length, rounded up to whole 32-bit words, with
    /// no shared mapping.
    pub fn private(bytes: usize) -> Self {
        let bytes = bytes.next_multiple_of(4);
        let (draw, address) = Self::draw_buffer(bytes);
        Self {
            _draw: draw,
            shared: None,
            address,
            bytes,
        }
    }

    /// Like [`Pixels::private`], also mapping a new world-writable file at `path`.
    ///
    /// Every call makes a new inode, so older mappings stay valid until their
    /// graphics contexts and the compositor release them.
    ///
    /// # Errors
    /// If the file cannot be created, sized, mapped or renamed into place.
    pub fn shared(path: &Path, bytes: usize) -> io::Result<Self> {
        let bytes = bytes.next_multiple_of(4);
        let sequence = FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let staging = path.with_extension(format!("shm.{sequence}.tmp"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o666)
            .open(&staging)?;
        let result = (|| {
            file.set_permissions(std::fs::Permissions::from_mode(0o666))?;
            file.set_len(bytes as u64)?;
            // SAFETY: the file was just created by this process under a unique
            // name, and nothing truncates it while it is mapped.
            let mapping = unsafe { MmapOptions::new().len(bytes).map_mut(&file) }?;
            std::fs::rename(&staging, path)?;
            let mut pixels = Self::private(bytes);
            pixels.shared = Some(UnsafeCell::new(mapping));
            Ok(pixels)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(staging);
        }
        result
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

    /// Zero the drawing buffer. The shared mapping is unchanged.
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

    /// Whether the drawing buffer differs from the shared mapping, which holds
    /// the last published pixels. Without a mapping it always does.
    pub fn differs_from_published(&self) -> bool {
        let Some(mapping) = &self.shared else {
            return true;
        };
        // SAFETY: only `publish` writes the mapping, and the caller's render
        // lock keeps it from running during this read.
        let map = unsafe { &*mapping.get() };
        let length = self.bytes.min(map.len());
        self.drawn()[..length] != map[..length]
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

    /// Copy the drawing buffer to the shared mapping and flush it. Does nothing
    /// without a mapping.
    ///
    /// # Errors
    /// If the mapping cannot be flushed. The pixels are copied anyway.
    pub fn publish(&self) -> io::Result<()> {
        let Some(mapping) = &self.shared else {
            return Ok(());
        };
        // SAFETY: only `publish` touches the mapping, and the caller's render
        // lock serializes publishes.
        let map = unsafe { &mut *mapping.get() };
        let length = self.bytes.min(map.len());
        map[..length].copy_from_slice(&self.drawn()[..length]);
        map.flush()
    }

    /// Write the drawing buffer to `target`, for debug dumps.
    ///
    /// # Errors
    /// Whatever `target` returns.
    pub fn write_to(&self, target: &mut impl Write) -> io::Result<()> {
        target.write_all(self.drawn())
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
    pub fn changed_rows(&self, drawn: &Pixels, stride: Stride) -> Rows {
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
    use std::os::unix::fs::MetadataExt;

    /// A file of `bytes` zeros that has no name, and the memory in it.
    fn shared(bytes: usize) -> (File, SharedPixels) {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = scratch(&format!("shared-{number}"));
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
        let pixels = Pixels::private(16);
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
        shared.copy_from(&Pixels::private(16), 12..20);
    }

    #[test]
    fn the_changed_rows_are_those_from_the_first_to_the_last_that_differ() {
        let pixels = Pixels::private(40);
        let (_file, mut shared) = shared(40);
        let stride = Stride(8);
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

    fn contents(pixels: &Pixels) -> Vec<u8> {
        let mut bytes = Vec::new();
        pixels.write_to(&mut bytes).expect("copy");
        bytes
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("sugarplum-{name}-test-{}.shm", std::process::id()))
    }

    #[test]
    fn resizing_replaces_the_file_and_keeps_the_old_mapping() {
        let path = scratch("backing");
        let old = Pixels::shared(&path, 64).expect("first backing");
        fill(&old, 0x11);
        let old_inode = std::fs::metadata(&path).expect("first file").ino();

        let new = Pixels::shared(&path, 16).expect("second backing");
        let metadata = std::fs::metadata(&path).expect("second file");
        std::fs::remove_file(&path).expect("remove test backing");

        assert_ne!(metadata.ino(), old_inode);
        assert_eq!(metadata.len(), 16);
        // A context still drawing at the old size must not fault or see the
        // new file's contents.
        assert_eq!(contents(&old), vec![0x11; 64]);
        assert!(new.is_blank());
    }

    #[test]
    fn clear_does_not_overwrite_published_shared_backing() {
        let path = scratch("clear");
        let pixels = Pixels::shared(&path, 64).expect("shared backing");
        fill(&pixels, 0x22);
        pixels.publish().expect("publish");
        assert_eq!(std::fs::read(&path).expect("published"), vec![0x22; 64]);

        pixels.clear();
        assert!(pixels.is_blank());
        assert_eq!(std::fs::read(&path).expect("after clear"), vec![0x22; 64]);
        std::fs::remove_file(&path).expect("remove test backing");
    }

    #[test]
    fn a_frame_differs_until_it_is_published() {
        assert!(Pixels::private(12).differs_from_published());

        let path = scratch("differs");
        let pixels = Pixels::shared(&path, 12).expect("shared backing");
        assert!(!pixels.differs_from_published());
        // SAFETY: byte 8 is inside the 12-byte buffer.
        let last = unsafe { pixels.address().add(8) };
        // SAFETY: the pointer is valid and unshared.
        unsafe { last.write(1) };
        assert!(pixels.differs_from_published());
        pixels.publish().expect("publish");
        assert!(!pixels.differs_from_published());
        std::fs::remove_file(&path).expect("remove test backing");
    }
}
