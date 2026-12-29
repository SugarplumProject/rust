use std::io;
use std::os::fd::OwnedFd;

use sugarplum_models::{BufferId, PixelSize, Rows};

use crate::WindowKey;

/// The shared memory apps draw their windows into, which the state machine
/// reads to pass clicks through transparent Dock pixels.
pub trait Backings {
    /// Make shared memory of `bytes` zero bytes that can be neither shrunk nor grown, to be known as `buffer`. Returns its
    /// descriptor, for the presenter.
    ///
    /// # Errors
    ///
    /// The system's, if it has no memory or descriptor left. There is no such buffer then.
    fn make_buffer(&mut self, buffer: BufferId, bytes: usize) -> io::Result<OwnedFd>;
    /// Drop a buffer, if there is one. The presenter's own mapping of the memory stays.
    fn drop_buffer(&mut self, buffer: BufferId);
    /// Copy `rows` of a frame of `size` pixels from a shared buffer that holds it, in packed rows, to the server's own copy of
    /// the window's pixels, which is what [`Backings::pixels`] returns. The presenter can write to the buffer at any time, so
    /// nobody reads the buffer but this. The rows are in the frame and the frame in the buffer.
    fn copy_rows(&mut self, key: WindowKey, size: PixelSize, buffer: BufferId, rows: Rows);
    /// Map a window's pixels if they are not mapped yet, in place of rows [`Backings::store`] kept. A failure is retried
    /// on the next frame.
    fn map(&mut self, key: WindowKey);
    /// Drop a mapping, once the window is resized or destroyed.
    fn unmap(&mut self, key: WindowKey);
    /// Drop a mapping because its window is gone, and with it the window's buffer file: what draws into it on the client's side
    /// learns only later that the window is gone. The default only drops the mapping.
    fn discard(&mut self, key: WindowKey) {
        self.unmap(key);
    }
    /// Keep whole rows of a window's `size` pixels (premultiplied BGRA, `size.width * 4` bytes a row) that the server read
    /// out of a client's own memory, starting at row `first_row`. The rows are kept in a buffer of the server's own, in
    /// place of a mapping the window has, and are what [`Backings::pixels`] then returns. Rows never stored are
    /// transparent.
    fn store(&mut self, key: WindowKey, size: PixelSize, first_row: u32, rows: &[u8]);
    /// A window's mapped pixels.
    fn pixels(&self, key: WindowKey) -> Option<&[u8]>;
}
