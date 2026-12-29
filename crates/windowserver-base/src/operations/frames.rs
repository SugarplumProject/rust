//! The pixels of a window: the frames an app draws, the shared buffers it draws them into, and the resolution it draws them at.

use std::os::fd::OwnedFd;

use sugarplum_ipc::{BUFFERS_PER_WINDOW, ServerMessage};
use sugarplum_models::display::backing_size;
use sugarplum_models::{
    BufferId, ConnectionId, ContextId, DisplayConfig, FrameNumber, PixelScale, PixelSize, Rows,
    Stride,
};

use crate::connection::PresentsFor;
use crate::shared_buffers::BufferPair;
use crate::{Backings, Event, Outgoing, Window, WindowKey, WindowServer};

/// The size in pixels that a frame of a window has now. `None` while the window has no extent: it takes no frame.
fn expected_frame(win: &Window, display: DisplayConfig) -> Option<PixelSize> {
    let scale = display.window_scale(win.resolution());
    let size = backing_size(win.rect().size, scale);
    (!win.rect().size.is_empty() && !size.is_empty()).then_some(size)
}

impl<B: Backings> WindowServer<B> {
    /// Make shared buffers for frames of `size` pixels of a window, in place of those it has. Returns them with their
    /// descriptors, or `None`, which changes nothing, if frames of the window have another size now, if its process may not
    /// have as much shared memory, or if the system does not give any.
    pub(crate) fn make_buffers(
        &mut self,
        presenter: ConnectionId,
        key: WindowKey,
        size: PixelSize,
        fx: &mut Outgoing,
    ) -> Option<(BufferPair, [OwnedFd; BUFFERS_PER_WINDOW])> {
        let (pid, wid) = key;
        let expected = expected_frame(self.scene.get(key)?, self.display());
        if expected != Some(size) {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                ?size,
                ?expected,
                "window buffers refused: a frame has another size"
            );
            return None;
        }
        let windows = self.scene.iter().filter(|win| win.pid() == pid);
        let others = windows
            .map(|win| (win.key(), win.backing_size()))
            .filter(|&(other, _)| other != key);
        let Some(pair) = self.shared_buffers.plan(presenter, size, others) else {
            peer_warn!(
                self,
                presenter,
                "window contents limit",
                pid = pid.0,
                wid = wid.0,
                ?size,
                "window buffers refused: the contents of the process's windows take as much memory as they may"
            );
            return None;
        };
        let mut make = |id| self.backings.make_buffer(id, pair.buffer_bytes());
        let made = make(pair.ids[0]).and_then(|first| Ok([first, make(pair.ids[1])?]));
        match made {
            Ok(descriptors) => {
                // Another presenter has to hear that the buffers it had are gone. This one knows.
                let others = self.shared_buffers.pair(key);
                if others.is_some_and(|pair| pair.presenter != presenter) {
                    self.drop_window_buffers(key, fx);
                }
                let replaced = self.shared_buffers.insert(key, pair);
                self.drop_buffers(replaced);
                tracing::debug!(pid = pid.0, wid = wid.0, ?pair, "window buffers made");
                Some((pair, descriptors))
            }
            Err(error) => {
                self.drop_buffers([pair]);
                peer_warn!(
                    self,
                    presenter,
                    "window buffers not made",
                    pid = pid.0,
                    wid = wid.0,
                    ?size,
                    %error,
                    "window buffers refused: the system gave no memory for them"
                );
                None
            }
        }
    }

    /// Drop the memory of buffers that no window has any more.
    pub(crate) fn drop_buffers(&mut self, pairs: impl IntoIterator<Item = BufferPair>) {
        for buffer in pairs.into_iter().flat_map(|pair| pair.ids) {
            self.backings.drop_buffer(buffer);
        }
    }

    /// The frame that a window had does not fit it any more: drop the server's copy of it, and the shared buffers. The presenter
    /// is told, because it cannot see the change. The window can have its old size again before the presenter looks, which would
    /// then take the lost frame for the one on screen.
    pub(crate) fn drop_contents(&mut self, key: WindowKey, fx: &mut Outgoing) {
        let had_frame = self.backings.pixels(key).is_some();
        self.backings.forget(key);
        let expected = self
            .scene
            .get(key)
            .and_then(|win| expected_frame(win, self.display()));
        // Nothing is lost if no frame was taken yet. A window that is being set up keeps buffers that still fit it.
        let size = self.shared_buffers.pair(key).map(|pair| pair.size);
        if !had_frame && size == expected {
            return;
        }
        self.drop_window_buffers(key, fx);
    }

    /// Drop the shared buffers of a window, if it has any, and tell the presenter that has them.
    pub(crate) fn drop_window_buffers(&mut self, key: WindowKey, fx: &mut Outgoing) {
        let Some(pair) = self.shared_buffers.forget_window(key) else {
            return;
        };
        self.drop_buffers([pair]);
        tracing::debug!(
            pid = key.0.0,
            wid = key.1.0,
            ?pair,
            "window buffers dropped"
        );
        let (wid, buffers) = (key.1, pair.ids);
        fx.send(
            pair.presenter,
            ServerMessage::BuffersDropped { wid, buffers },
        );
    }

    /// What the render server is told of the window: its layer context, and the frames it takes. `None` if it has no context.
    pub(crate) fn layer_context_message(&self, key: WindowKey) -> Option<ServerMessage> {
        let win = self.scene.get(key).filter(|win| win.has_layer_context())?;
        let display = self.display();
        Some(ServerMessage::WindowLayerContext {
            wid: win.wid(),
            context: win.layer_context,
            size: expected_frame(win, display).unwrap_or_default(),
            scale: display.window_scale(win.resolution()),
        })
    }

    /// Say which layer context fills a window. With [`ContextId::NONE`] none does any more: the window keeps its last frame, and
    /// the render server lets go of it.
    pub(crate) fn set_layer_context(
        &mut self,
        key: WindowKey,
        context: ContextId,
        fx: &mut Outgoing,
    ) {
        let before = self.layer_context_message(key);
        let Some(win) = self.scene.get_mut(key) else {
            return;
        };
        win.layer_context = context;
        tracing::debug!(
            pid = key.0.0,
            wid = key.1.0,
            context = context.0,
            "window layer context set"
        );
        self.layer_context_changed(key, before.as_ref(), fx);
    }

    /// Tell the render server if a window's layer context or the frames it takes are no longer as `before`
    /// ([`Self::layer_context_message`]).
    pub(crate) fn layer_context_changed(
        &mut self,
        key: WindowKey,
        before: Option<&ServerMessage>,
        fx: &mut Outgoing,
    ) {
        let now = self.layer_context_message(key);
        let render_server = self.connections.presenter_of(PresentsFor::LayerContexts);
        let Some(render_server) = render_server.filter(|_| now.as_ref() != before) else {
            return;
        };
        if let Some(message) = now {
            fx.send(render_server, message);
            return;
        }
        // Not if the app's own presenter draws the window now.
        let pair = self.shared_buffers.pair(key);
        if pair.is_none_or(|pair| pair.presenter == render_server) {
            self.drop_window_buffers(key, fx);
            if let Some(win) = self.scene.get_mut(key) {
                win.client_backing.presented = false;
            }
        }
        fx.send(render_server, ServerMessage::WindowGone { wid: key.1 });
    }

    /// Take the frame that a presenter wrote to one of a window's shared buffers, of which `rows` differ from the last one
    /// that was taken. The rows are copied, and nothing reads the buffer after this. Returns whether the frame was taken,
    /// which changes the screen, or `None` if the presenter has no such buffer of the window.
    pub(crate) fn take_buffer(
        &mut self,
        presenter: ConnectionId,
        key: WindowKey,
        buffer: BufferId,
        frame: FrameNumber,
        rows: Rows,
        fx: &mut Outgoing,
    ) -> Option<bool> {
        /// One line for each frame that a window took from its presenter. The harness reads it.
        fn log_frame(win: &Window, frame: FrameNumber) {
            let (pid, wid) = win.key();
            tracing::info!(
                pid = pid.0,
                wid = wid.0,
                pos = %format_args!("({},{})", win.rect().origin.x, win.rect().origin.y),
                size = %format_args!("{}x{}", win.rect().size.width, win.rect().size.height),
                backing = %format_args!("{}x{}", win.backing_size.width, win.backing_size.height),
                stride = %win.stride(),
                seq = frame.0,
                "window flushed"
            );
        }

        let size = self.shared_buffers.frame_size(key, presenter, buffer)?;
        let display = self.display();
        let win = self.scene.get_mut(key)?;
        // The window may have another size since the buffer was made or the frame was drawn.
        let expected = expected_frame(win, display);
        if expected != Some(size) || !rows.fit(size) {
            tracing::debug!(
                pid = key.0.0,
                wid = key.1.0,
                ?size,
                ?expected,
                ?rows,
                frame = frame.0,
                "presenter frame refused"
            );
            return Some(false);
        }
        // The buffer holds the whole frame. All of it is needed if the server does not have the frame before this one: it was
        // dropped with a size, or a Mach client drew the window since.
        let has_previous = win.backing_size == size && win.client_backing.presented;
        let rows = if has_previous { rows } else { Rows::all(size) };
        self.backings.copy_rows(key, size, buffer, rows);
        fx.copied += rows.bytes(Stride::packed(size.width)).len();
        win.take_frame(size, rows);
        log_frame(win, frame);
        self.client_backing_presented(key);
        Some(true)
    }

    /// Keep whole rows of a window's `size` pixels, from row `first_row` ([`Backings::store`]), and take what is kept as
    /// its next frame. Returns whether the screen changed: not if there is no such window.
    pub(crate) fn store_frame(
        &mut self,
        key: WindowKey,
        size: PixelSize,
        first_row: u32,
        rows: &[u8],
    ) -> bool {
        let Some(win) = self.scene.get_mut(key) else {
            return false;
        };
        let stride = Stride::packed(size.width);
        let stored = Rows {
            first: first_row,
            count: u32::try_from(rows.len() / stride.bytes().max(1)).unwrap_or(u32::MAX),
        };
        win.take_frame(size, stored);
        self.backings.store(key, size, first_row, rows);
        true
    }

    /// Set a window's resolution, which drops pixels of another size.
    pub(crate) fn set_window_resolution(
        &mut self,
        key: WindowKey,
        resolution: PixelScale,
        fx: &mut Outgoing,
    ) {
        let display = self.display();
        let layer_context = self.layer_context_message(key);
        let Some(change) = self.scene.set_resolution(key, resolution, display) else {
            return;
        };
        if change.frame_dropped {
            self.drop_contents(key, fx);
        }
        self.layer_context_changed(key, layer_context.as_ref(), fx);
        if let Some(size) = change.pixels {
            fx.events.push(Event::WindowResized { key, size });
        }
    }
}
