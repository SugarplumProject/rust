//! The compositor's part of the shared buffers for the tests: memory that both a test, as the presenter, and the server see.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;

use rustc_hash::FxHashMap;
use sugarplum_models::{BufferId, PixelSize, Rows, Stride};
use sugarplum_windowserver_base::{Backings, WindowKey};

/// Shared buffers and window pixels as the compositor keeps them. A row outside a buffer or a frame panics, because the
/// compositor relies on the server for the check.
#[derive(Default)]
pub(crate) struct SharedMemory {
    buffers: RefCell<BTreeMap<BufferId, Vec<u8>>>,
    pixels: FxHashMap<WindowKey, Vec<u8>>,
    /// How many more buffers the system has memory for. `None` is any number.
    pub(crate) left: Cell<Option<usize>>,
    /// A window's next frame in its own file, which the server maps on the flush.
    pub(crate) staged: RefCell<FxHashMap<WindowKey, Vec<u8>>>,
}

impl SharedMemory {
    /// Write to a buffer through the presenter's mapping, from byte `at` on.
    pub(crate) fn write(&self, buffer: BufferId, at: usize, bytes: &[u8]) {
        let mut buffers = self.buffers.borrow_mut();
        let buffer = buffers.get_mut(&buffer).expect("the server has the buffer");
        buffer[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// The buffers that the server has, oldest first.
    pub(crate) fn buffers(&self) -> Vec<BufferId> {
        self.buffers.borrow().keys().copied().collect()
    }
}

impl Backings for SharedMemory {
    fn make_buffer(&mut self, buffer: BufferId, bytes: usize) -> io::Result<OwnedFd> {
        if let Some(left) = self.left.get() {
            let left = left.checked_sub(1).ok_or(io::ErrorKind::OutOfMemory)?;
            self.left.set(Some(left));
        }
        let known = self.buffers.get_mut().insert(buffer, vec![0; bytes]);
        assert!(known.is_none(), "{buffer} was used before");
        // Any descriptor will do: the test writes with `write`.
        Ok(File::open("/dev/null")?.into())
    }

    fn drop_buffer(&mut self, buffer: BufferId) {
        self.buffers.get_mut().remove(&buffer);
    }

    fn copy_rows(&mut self, key: WindowKey, size: PixelSize, buffer: BufferId, rows: Rows) {
        let stride = Stride::packed(size.width);
        let frame = Rows::all(size).bytes(stride).len();
        let pixels = self.pixels.entry(key).or_default();
        if pixels.len() != frame {
            *pixels = vec![0; frame];
        }
        let rows = rows.bytes(stride);
        pixels[rows.clone()].copy_from_slice(&self.buffers.get_mut()[&buffer][rows]);
    }

    fn map(&mut self, key: WindowKey) {
        if let Some(pixels) = self.staged.get_mut().remove(&key) {
            self.pixels.insert(key, pixels);
        }
    }

    fn unmap(&mut self, key: WindowKey) {
        self.pixels.remove(&key);
    }

    fn store(&mut self, _: WindowKey, _: PixelSize, _: u32, _: &[u8]) {}

    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        self.pixels.get(&key).map(Vec::as_slice)
    }
}
