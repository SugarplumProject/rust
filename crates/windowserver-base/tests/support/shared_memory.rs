//! The compositor's part of the shared buffers for the tests: memory that both a test, as the render server, and the server see.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;

use rustc_hash::FxHashMap;
use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_models::{BufferId, ConnectionId, FrameNumber, PixelSize, RowBytes, Rows, WindowId};
use sugarplum_windowserver_base::{Backings, Outgoing, ToClient, WindowKey, WindowServer};

/// Shared buffers and window pixels as the compositor keeps them. A row outside a buffer or a frame panics, because the
/// compositor relies on the server for the check.
#[derive(Default)]
pub(crate) struct SharedMemory {
    buffers: RefCell<BTreeMap<BufferId, Vec<u8>>>,
    pixels: FxHashMap<WindowKey, (PixelSize, Vec<u8>)>,
    /// How many more buffers the system has memory for. `None` is any number.
    pub(crate) left: Cell<Option<usize>>,
}

impl SharedMemory {
    /// Write to a buffer through the render server's mapping, from byte `at` on.
    pub(crate) fn write(&self, buffer: BufferId, at: usize, bytes: &[u8]) {
        let mut buffers = self.buffers.borrow_mut();
        let buffer = buffers.get_mut(&buffer).expect("the server has the buffer");
        buffer[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// The buffers that the server has, oldest first.
    #[allow(
        dead_code,
        reason = "not each test binary that includes this counts the buffers"
    )]
    pub(crate) fn buffers(&self) -> Vec<BufferId> {
        self.buffers.borrow().keys().copied().collect()
    }

    /// The copy of a window's `size` pixels, transparent if there was none of that size.
    fn owned(&mut self, key: WindowKey, size: PixelSize) -> &mut [u8] {
        let blank = || (size, vec![0; frame_bytes(size)]);
        let owned = self.pixels.entry(key).or_insert_with(blank);
        if owned.0 != size {
            *owned = blank();
        }
        &mut owned.1
    }
}

fn frame_bytes(size: PixelSize) -> usize {
    Rows::all(size).bytes(RowBytes::packed(size.width)).len()
}

/// Draw a window as the render server does that has no buffers for it yet: ask for them, write the frame's first `pixels` to
/// one, the rest of which is transparent, and present it. Returns what the server did with the frame, or with the request if
/// it gave no buffers.
pub(crate) fn present_frame(
    server: &mut WindowServer<SharedMemory>,
    render_server: ConnectionId,
    wid: WindowId,
    size: PixelSize,
    pixels: &[u8],
) -> Outgoing {
    let fx = server.handle(
        render_server,
        FromRenderServer::RequestBuffers { wid, size },
    );
    let mut answers = fx.deliveries.iter();
    let given = answers.find_map(|sent| match sent.message {
        ToClient::RenderServer(ToRenderServer::WindowBuffers { buffers, .. }) => Some(buffers[0]),
        _ => None,
    });
    let Some(buffer) = given else {
        return fx;
    };
    server.backings().write(buffer, 0, pixels);
    let message = FromRenderServer::Flush {
        wid,
        buffer,
        frame: FrameNumber(1),
        rows: Rows::all(size),
    };
    server.handle(render_server, message)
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
        let rows = rows.bytes(RowBytes::packed(size.width));
        let source = self.buffers.get_mut()[&buffer][rows.clone()].to_vec();
        self.owned(key, size)[rows].copy_from_slice(&source);
    }

    fn forget(&mut self, key: WindowKey) {
        self.pixels.remove(&key);
    }

    fn store(&mut self, key: WindowKey, size: PixelSize, first_row: u32, rows: &[u8]) {
        let at = RowBytes::packed(size.width).bytes() * first_row as usize;
        self.owned(key, size)[at..at + rows.len()].copy_from_slice(rows);
    }

    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        self.pixels.get(&key).map(|(_, bytes)| bytes.as_slice())
    }
}
