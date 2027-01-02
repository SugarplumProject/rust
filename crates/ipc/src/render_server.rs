//! What WindowServer and the render server send each other.
//!
//! The **render server** is the process that draws the layers of all apps (`com.apple.CARenderServer`): it draws every window that
//! shows a layer context, its own or a surface's, whichever process owns it. Its connection begins with
//! [`Hello::RenderServer`](crate::Hello::RenderServer), which is answered with [`ToRenderServer::Attached`] or
//! [`ToRenderServer::Refused`]. WindowServer accepts it only from the program that it was started to trust as the render server,
//! which it recognizes by the process that opened the socket, and only once in a session, which ends when the connection closes.
//!
//! A window that shows no layer context is answered with [`ToRenderServer::WindowGone`], like one that does not exist. The render
//! server is told of the windows with [`ToRenderServer::WindowLayers`].

use serde::{Deserialize, Serialize};
use sugarplum_models::{BufferId, FrameNumber, PixelSize, RowBytes, Rows, WindowId, WindowLayers};

/// How many shared buffers a window has: the render server draws the next frame into one while the server may still read the
/// other.
pub const BUFFERS_PER_WINDOW: usize = 2;

/// A message from the render server to WindowServer, about a window that shows a layer context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromRenderServer {
    /// Ask for shared buffers to draw a window. Answered with [`WindowBuffers`](ToRenderServer::WindowBuffers), with
    /// [`BuffersRefused`](ToRenderServer::BuffersRefused), or with [`WindowGone`](ToRenderServer::WindowGone) for a window that
    /// does not exist.
    ///
    /// The buffers replace the pair the window has, which the server drops at once. A refused request changes nothing.
    RequestBuffers {
        /// The window.
        wid: WindowId,
        /// The size of a frame, which has to be the size in pixels that the server expects of the window now.
        size: PixelSize,
    },
    /// Show the frame that the presenter wrote to a buffer. From here on the buffer is the server's, and the presenter must
    /// not write to it until [`BufferReleased`](ToRenderServer::BufferReleased) gives it back. If it does, only the
    /// pixels of its own window are spoiled.
    ///
    /// Every one that names a live buffer is answered with exactly one `BufferReleased`. A buffer is live from its
    /// [`WindowBuffers`](ToRenderServer::WindowBuffers) until the server drops the pair. One that names a dropped
    /// buffer, which it can if it crossed the message that says so, is ignored. So the presenter forgets what it presented in
    /// buffers that are [dropped](ToRenderServer::BuffersDropped) or replaced by a new pair, and presents the window
    /// again. One for a window that does not exist is answered with [`WindowGone`](ToRenderServer::WindowGone).
    Flush {
        /// The window.
        wid: WindowId,
        /// The buffer, which holds the whole frame.
        buffer: BufferId,
        /// The presenter's frame counter.
        frame: FrameNumber,
        /// Every row that differs from the last frame of the window that the server took.
        rows: Rows,
    },
}

/// A message from WindowServer to the render server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToRenderServer {
    /// The answer to [`Hello::RenderServer`](crate::Hello::RenderServer): the connection is now that of the presenter, which draws
    /// the windows that show layer contexts.
    Attached,
    /// The other answer to [`Hello::RenderServer`](crate::Hello::RenderServer): the sender is not the program that WindowServer
    /// takes for the render server, or there is one already. WindowServer then closes the connection.
    Refused,
    /// The shared buffers for a window, in answer to a [`RequestBuffers`](FromRenderServer::RequestBuffers). The
    /// message comes with one descriptor for each buffer, in the same order
    /// ([`send_with_descriptors`](crate::send_with_descriptors)): memory of `size.height * stride` bytes, all zero, that can be
    /// neither shrunk nor grown.
    ///
    /// The pair takes the place of the one the window had. The server has dropped that one already, so the presenter does too,
    /// also what it has presented in it and was not told of: the server does not have those frames for sure.
    ///
    /// The server drops a pair when it drops the window's contents or the window shows no layer context any more
    /// ([`BuffersDropped`](Self::BuffersDropped) says so), and when the window goes ([`WindowGone`](Self::WindowGone)).
    WindowBuffers {
        /// The window.
        wid: WindowId,
        /// The size of a frame.
        size: PixelSize,
        /// Bytes per row: those of the pixels, and none after them.
        stride: RowBytes,
        /// The buffers.
        buffers: [BufferId; BUFFERS_PER_WINDOW],
    },
    /// The window gets no buffers of this size: it is not the size the server expects of the window now, or there is no
    /// memory left, or the contents of the process's windows take as much as they may, or the presenter has not taken the
    /// last buffers it was sent. The pair the window had stays.
    BuffersRefused {
        /// The window.
        wid: WindowId,
        /// The size that was asked for.
        size: PixelSize,
    },
    /// The server does not read a buffer any more, so the presenter may write to it again. Answers one [`Flush`](FromRenderServer::Flush).
    BufferReleased {
        /// The window.
        wid: WindowId,
        /// The buffer.
        buffer: BufferId,
        /// The frame that was in it.
        frame: FrameNumber,
        /// Whether the server took the frame. It does not if the window has another size by now or the buffer does not have the
        /// rows, and then the next frame has to name the rows of this one too.
        taken: bool,
    },
    /// The server dropped a window's pair, because the contents it had of the window went with a new size or resolution. It
    /// drops the buffers for a size that the window no longer has too. The window may have its old size again by now, so the
    /// presenter asks for new buffers and presents the window whole, also if nothing in it changed.
    BuffersDropped {
        /// The window.
        wid: WindowId,
        /// The pair. If the presenter has another one by now, there is nothing to do.
        buffers: [BufferId; BUFFERS_PER_WINDOW],
    },
    /// A window shows no layer context (any more), or does not exist in the server: it was released, or the Mach connection that
    /// owned it went away, or the presenter named a window the server never had. The presenter, which cannot see that (it
    /// happens over Mach, inside Apple's SkyLight), drops everything it keeps for `wid` and stops sending it.
    WindowGone {
        /// The window.
        wid: WindowId,
    },
    /// Which layer contexts a window shows, and how to draw them. The render server is sent this for every window that shows one
    /// when it attaches, and again when anything in it changes.
    ///
    /// A context may be one that the render server does not have yet: its app tells the two servers of it separately.
    WindowLayers(WindowLayers),
}

impl ToRenderServer {
    /// How many descriptors the message comes with ([`send_with_descriptors`](crate::send_with_descriptors)).
    #[must_use]
    pub const fn descriptors(&self) -> usize {
        match self {
            Self::WindowBuffers { .. } => BUFFERS_PER_WINDOW,
            _ => 0,
        }
    }
}
