use std::io;
use std::os::fd::OwnedFd;

use sugarplum_models::{BufferId, PixelSize, Rows};

use crate::WindowKey;

/// The shared memory the render server draws windows into, and the server's own copy of the windows' pixels. The state
/// machine reads the copy to pass clicks through transparent Dock pixels.
pub trait Backings {
    /// Make shared memory of `bytes` zero bytes that can be neither shrunk nor grown, to be known as `buffer`. Returns its
    /// descriptor, for the render server.
    ///
    /// # Errors
    ///
    /// The system's, if it has no memory or descriptor left. There is no such buffer then.
    fn make_buffer(&mut self, buffer: BufferId, bytes: usize) -> io::Result<OwnedFd>;
    /// Drop a buffer, if there is one. The render server's own mapping of the memory stays.
    fn drop_buffer(&mut self, buffer: BufferId);
    /// Copy `rows` of a frame of `size` pixels from a shared buffer that holds it, in packed rows, to the server's own copy of
    /// the window's pixels, which is what [`Backings::pixels`] returns. The render server can write to the buffer at any time,
    /// so nobody reads the buffer but this. The rows are in the frame and the frame in the buffer.
    fn copy_rows(&mut self, key: WindowKey, size: PixelSize, buffer: BufferId, rows: Rows);
    /// Drop the copy of a window's pixels, because the window has another size or is gone.
    fn forget(&mut self, key: WindowKey);
    /// Keep whole rows of a window's `size` pixels (premultiplied BGRA, `size.width * 4` bytes a row) that the server read
    /// out of a client's own memory, starting at row `first_row`. They go into the copy that [`Backings::pixels`]
    /// returns. Rows never stored are transparent.
    fn store(&mut self, key: WindowKey, size: PixelSize, first_row: u32, rows: &[u8]);
    /// The server's own copy of a window's pixels, in packed rows.
    fn pixels(&self, key: WindowKey) -> Option<&[u8]>;
}
