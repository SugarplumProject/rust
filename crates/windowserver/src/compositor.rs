//! What both backends share: the server state, the client sockets, the windows' pixels and the screenshot requests waiting for
//! a renderer.

use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use calloop::generic::Generic;
use calloop::{InsertError, Interest, Mode};
use rustc_hash::FxHashMap;
use sugarplum_models::{BufferId, HostTime, PixelSize, RowBytes, Rows, ScreenshotError};
use sugarplum_windowserver_base::{
    Backings, Input, Outgoing, ScreenshotRequest, ScrollReport, Scroller, WindowKey,
    WindowListRequest, WindowServer,
};

use crate::ipc::IpcServer;
use crate::shared_buffer::SharedBuffer;

/// How long the screen may go without being drawn again.
pub const IDLE_REDRAW: Duration = Duration::from_millis(250);

/// The present on the host's monotonic clock, which Darling's processes share.
fn host_time() -> HostTime {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    HostTime::new(Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

/// The server's own copy of a window's pixels, in packed rows: of the frames in the window's shared buffers
/// ([`Backings::copy_rows`]), or of what a Mach client flushed from its backing ([`Backings::store`]).
struct Pixels {
    size: PixelSize,
    bytes: Vec<u8>,
}

/// The windows' pixels, and the shared buffers that the render server draws them into.
#[derive(Default)]
pub struct Mappings {
    windows: FxHashMap<WindowKey, Pixels>,
    buffers: FxHashMap<BufferId, SharedBuffer>,
}

impl Mappings {
    /// The copy of a window's `size` pixels. It is transparent if there was none of that size.
    fn owned(
        windows: &mut FxHashMap<WindowKey, Pixels>,
        key: WindowKey,
        size: PixelSize,
    ) -> &mut [u8] {
        let blank = || Pixels {
            size,
            bytes: vec![0; Rows::all(size).bytes(RowBytes::packed(size.width)).len()],
        };
        let pixels = windows.entry(key).or_insert_with(blank);
        if pixels.size != size {
            *pixels = blank();
        }
        &mut pixels.bytes
    }
}

impl Backings for Mappings {
    fn make_buffer(&mut self, buffer: BufferId, bytes: usize) -> io::Result<OwnedFd> {
        let (made, descriptor) = SharedBuffer::make(bytes)?;
        self.buffers.insert(buffer, made);
        Ok(descriptor)
    }

    fn drop_buffer(&mut self, buffer: BufferId) {
        self.buffers.remove(&buffer);
    }

    fn copy_rows(&mut self, key: WindowKey, size: PixelSize, buffer: BufferId, rows: Rows) {
        let started = Instant::now();
        let range = rows.bytes(RowBytes::packed(size.width));
        let at = range.start;
        let target = Self::owned(&mut self.windows, key, size).get_mut(range);
        let copied = match (self.buffers.get(&buffer), target) {
            (Some(source), Some(target)) => source.copy_to(at, target),
            _ => false,
        };
        // The server checks both before it asks.
        if !copied {
            tracing::error!(pid = key.0.0, wid = key.1.0, ?size, %buffer, ?rows, "rows that are in no buffer not copied");
            return;
        }
        tracing::debug!(
            pid = key.0.0,
            wid = key.1.0,
            width = size.width,
            rows = rows.count,
            copy_us = started.elapsed().as_micros() as u64,
            "frame copied"
        );
    }

    fn forget(&mut self, key: WindowKey) {
        self.windows.remove(&key);
    }

    fn store(&mut self, key: WindowKey, size: PixelSize, first_row: u32, rows: &[u8]) {
        let bytes = Self::owned(&mut self.windows, key, size);
        let at = RowBytes::packed(size.width).bytes() * first_row as usize;
        match bytes.get_mut(at..at + rows.len()) {
            Some(target) => target.copy_from_slice(rows),
            None => tracing::debug!(
                pid = key.0.0,
                wid = key.1.0,
                first_row,
                len = rows.len(),
                "rows outside the window's buffer"
            ),
        }
    }

    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        self.windows.get(&key).map(|pixels| pixels.bytes.as_slice())
    }
}

/// For `?` on [`calloop::LoopHandle::insert_source`], whose error carries the
/// source back.
pub fn insert_error<T>(error: InsertError<T>) -> anyhow::Error {
    error.error.into()
}

pub struct Compositor {
    pub server: WindowServer<Mappings>,
    ipc: IpcServer,
    scroller: Scroller,
    screenshots: Vec<ScreenshotRequest>,
    /// Where window lists go: the screenshot directory.
    debug_dir: PathBuf,
}

impl Compositor {
    pub fn new(server: WindowServer<Mappings>, ipc: IpcServer, debug_dir: PathBuf) -> Self {
        Self {
            server,
            ipc,
            scroller: Scroller::default(),
            screenshots: Vec::new(),
            debug_dir,
        }
    }

    /// The event source that calls for [`Compositor::poll`].
    pub fn client_source(&self) -> io::Result<Generic<OwnedFd>> {
        Ok(Generic::new(
            self.ipc.readiness_fd()?,
            Interest::READ,
            Mode::Level,
        ))
    }

    /// Write the events queued while dispatching.
    pub fn flush(&mut self) {
        self.ipc.flush();
    }

    pub fn resume_accepting(&mut self) {
        self.ipc.resume_accepting();
    }

    /// Serve the clients. Of the returned effects, only that the screen changed and that the session is over are left to do.
    pub fn poll(&mut self) -> Outgoing {
        self.advance();
        let mut effects = self.ipc.poll(&mut self.server);
        self.screenshots.append(&mut effects.screenshots);
        for request in effects.window_lists.drain(..) {
            self.write_window_list(&request);
        }
        effects
    }

    /// Write a window list (atomically, like a screenshot) and answer the requester.
    fn write_window_list(&mut self, request: &WindowListRequest) {
        let path = self.debug_dir.join(request.name.as_str());
        let temp = self
            .debug_dir
            .join(format!(".window-list-{}.tmp", std::process::id()));
        let written = fs::create_dir_all(&self.debug_dir)
            .and_then(|()| fs::write(&temp, &request.json))
            .and_then(|()| fs::rename(&temp, &path));
        let result = match written {
            Ok(()) => {
                tracing::info!(path = %path.display(), windows = request.count, "window list saved");
                Ok(())
            }
            Err(error) => {
                let _ = fs::remove_file(&temp);
                tracing::warn!(name = %request.name, %error, "window list failed");
                Err(ScreenshotError::Write)
            }
        };
        self.ipc.clients.deliver(request.answer(result));
    }

    /// Route input. The returned effects have no deliveries left in them.
    pub fn input(&mut self, input: Input) -> Outgoing {
        if input == Input::ReleaseAll {
            self.scroller.release();
        }
        let mut effects = self.server.input(input, host_time());
        self.deliver(&mut effects);
        effects
    }

    /// Route what a wheel or a trackpad did, if it is enough to scroll.
    pub fn scroll(&mut self, report: ScrollReport) -> Outgoing {
        let mut effects = Outgoing::default();
        for scroll in self.scroller.report(report) {
            effects.redraw |= self.input(Input::Scroll(scroll)).redraw;
        }
        effects
    }

    /// Move the window fades to the present, and return whether any is running. A front app report that has waited too long
    /// for the relay is given up.
    pub fn tick(&mut self) -> bool {
        self.advance();
        self.server.tick(host_time())
    }

    /// Whether anything waits for [`Compositor::tick`]: a window fade, or a front app report.
    pub fn needs_ticks(&self) -> bool {
        self.server.fading() || self.server.awaits_front_report()
    }

    /// Tell the server the time.
    fn advance(&mut self) {
        let mut effects = self.server.advance(host_time());
        self.deliver(&mut effects);
    }

    /// Take the screenshot requests received so far.
    pub fn take_screenshots(&mut self) -> Vec<ScreenshotRequest> {
        std::mem::take(&mut self.screenshots)
    }

    /// Reply to a screenshot request.
    pub fn complete_screenshot(
        &mut self,
        request: &ScreenshotRequest,
        result: Result<PixelSize, ScreenshotError>,
    ) {
        self.ipc.clients.deliver(request.answer(result));
    }

    fn deliver(&mut self, effects: &mut Outgoing) {
        for delivery in effects.deliveries.drain(..) {
            self.ipc.clients.deliver(delivery);
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{Pid, WindowId};

    use super::*;

    #[test]
    fn a_window_keeps_its_own_copy_of_what_was_in_a_buffer() {
        let key: WindowKey = (Pid(1), WindowId(1));
        let size = PixelSize::new(1, 3);
        let buffer = BufferId(1);
        let mut mappings = Mappings::default();
        let descriptor = mappings.make_buffer(buffer, 12).unwrap();
        let draw = |byte: u8| {
            assert_eq!(rustix::io::pwrite(&descriptor, &[byte; 12], 0), Ok(12));
        };
        draw(1);
        mappings.copy_rows(key, size, buffer, Rows::all(size));
        // The render server draws on, and only the rows that are asked for are copied.
        draw(2);
        assert_eq!(mappings.pixels(key), Some(&[1; 12][..]));
        mappings.copy_rows(key, size, buffer, Rows { first: 1, count: 1 });
        let mixed = [1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1];
        assert_eq!(mappings.pixels(key), Some(&mixed[..]));
        // It stays when the buffer goes, and rows of a buffer that is gone or too small change nothing.
        mappings.drop_buffer(buffer);
        mappings.copy_rows(key, size, buffer, Rows::all(size));
        assert_eq!(mappings.pixels(key), Some(&mixed[..]));
        let short = BufferId(2);
        let _descriptor = mappings.make_buffer(short, 8).unwrap();
        mappings.copy_rows(key, size, short, Rows::all(size));
        assert_eq!(mappings.pixels(key), Some(&mixed[..]));
    }

    #[test]
    fn stored_rows_are_kept_in_a_copy_of_the_windows_size() {
        let key: WindowKey = (Pid(1), WindowId(1));
        let mut mappings = Mappings::default();
        let size = PixelSize::new(2, 3);
        // One row of three: the others are transparent.
        mappings.store(key, size, 1, &[9; 8]);
        let mut want = [0u8; 24];
        want[8..16].fill(9);
        assert_eq!(mappings.pixels(key), Some(&want[..]));
        mappings.store(key, size, 2, &[4; 8]);
        want[16..].fill(4);
        assert_eq!(mappings.pixels(key), Some(&want[..]));
        // Rows that do not fit change nothing.
        mappings.store(key, size, 2, &[1; 16]);
        assert_eq!(mappings.pixels(key), Some(&want[..]));
        // Another size starts again.
        mappings.store(key, PixelSize::new(1, 1), 0, &[5; 4]);
        assert_eq!(mappings.pixels(key), Some(&[5; 4][..]));
        // A window that is forgotten has no pixels.
        mappings.forget(key);
        assert!(mappings.pixels(key).is_none());
    }
}
