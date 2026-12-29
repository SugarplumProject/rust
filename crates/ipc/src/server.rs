//! Messages from WindowServer.

use serde::{Deserialize, Serialize};
use sugarplum_models::{
    BufferId, ContextId, DisplayConfig, FrameNumber, MemoryAccess, PixelScale, PixelSize,
    PortHandle, ProcessSerialNumber, ScreenshotError, Seq, Stride, WindowId,
};

/// How many shared buffers a window has: the app draws the next frame into one while the server may still read the other.
pub const BUFFERS_PER_WINDOW: usize = 2;

/// A message from WindowServer to a client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    /// The sender of a [`ClientMessage::Present`](crate::ClientMessage::Present) is now its process's presenter, or that of a
    /// [`ClientMessage::PresentLayerContexts`](crate::ClientMessage::PresentLayerContexts) the render server's.
    PresenterAttached {
        /// The session's display, whose scale decides the size a frame must have.
        display: DisplayConfig,
    },
    /// The sender of a [`ClientMessage::Present`](crate::ClientMessage::Present) is not its process's presenter: the process
    /// has no Mach connection, it still has another presenter, or it is not known to be the one that opened the socket. Or
    /// WindowServer takes no render server, or has one already.
    PresenterRefused,
    /// The answer to a [`ClientMessage::MachRequest`](crate::ClientMessage::MachRequest).
    MachReply {
        /// The request's token.
        token: Seq,
        /// The reply message and its out-of-line blob, see [`mach`](crate::mach).
        #[serde(with = "serde_bytes")]
        payload: Vec<u8>,
    },
    /// Make a memory object of `size` bytes (rounded up to pages) in the relay, filed under `handle`, which
    /// WindowServer chose with [`PortHandle::memory`]. A later [`ServerMessage::MachReply`] may name the
    /// handle in a port descriptor, which gives the client a send right to the object.
    MachMemoryCreate {
        /// The object's handle on this connection.
        handle: PortHandle,
        /// Its size in bytes.
        size: u32,
        /// How the client may map it. The server asks for read-only for every page it fills and the client only
        /// reads.
        access: MemoryAccess,
    },
    /// Write into a memory object.
    MachMemoryWrite {
        /// The object.
        handle: PortHandle,
        /// Where to write.
        offset: u32,
        /// What to write.
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// Read `len` bytes at `offset` of a memory object, answered with
    /// [`ClientMessage::MachMemoryData`](crate::ClientMessage::MachMemoryData) carrying `token`.
    MachMemoryRead {
        /// The object.
        handle: PortHandle,
        /// Where to read.
        offset: u32,
        /// How many bytes.
        len: u32,
        /// Names the answer.
        token: Seq,
    },
    /// Drop a memory object.
    MachMemoryDestroy {
        /// The object.
        handle: PortHandle,
    },
    /// Wake a Mach client: send the bare 24-byte message with id 0 that tells it to fetch its events
    /// (`GetPortStreamOutofline`) to the send right the relay holds under `port`. `port` is the handle the
    /// client's `NewConnectionPort` named as its event port, and the relay refuses any handle that is not a
    /// send right it holds for this connection. The send never blocks: a full queue means a wakeup is already
    /// pending, and a dead port means the client is gone, so neither is an error.
    MachWake {
        /// The event port's handle on this connection.
        port: PortHandle,
    },
    /// Signal the Mach semaphore whose send right the relay holds under `port`, and give the right up: the handle is
    /// consumed. A client blocks on such a semaphore until the server has done what it asked for in a one-way request
    /// (`ReenableUpdateForConnectionSync`). The relay refuses any handle that is not a send right it holds for this
    /// connection. It does not check that the right is a semaphore's: the signal then fails, and the right is given up
    /// all the same. A semaphore that is gone means the client is, so it is not an error.
    MachSignal {
        /// The semaphore's handle on this connection.
        port: PortHandle,
    },
    /// Tell LaunchServices that the app with this serial number is in front, on the relay's control socket. WindowServer
    /// tells it on Big Sur, but ours runs outside Darling. The relay answers every one with
    /// [`ClientMessage::MachFrontAppReported`](crate::ClientMessage::MachFrontAppReported) carrying `token`.
    MachFrontApp {
        /// The app.
        psn: ProcessSerialNumber,
        /// Names the answer.
        token: Seq,
    },
    /// The shared buffers for a window, in answer to a [`ClientMessage::RequestBuffers`](crate::ClientMessage::RequestBuffers).
    /// The message comes with one descriptor for each buffer, in the same order
    /// ([`send_with_descriptors`](crate::send_with_descriptors)): memory of `size.height * stride` bytes, all zero, that can be
    /// neither shrunk nor grown.
    ///
    /// The pair takes the place of the one the window had. The server has dropped that one already, so the presenter does too,
    /// also what it has presented in it and was not told of: the server does not have those frames for sure.
    ///
    /// The server drops a pair when it drops the window's contents ([`BuffersDropped`](Self::BuffersDropped) says so), when the
    /// window goes ([`WindowGone`](Self::WindowGone)), and when the presenter's connection closes.
    WindowBuffers {
        /// The window.
        wid: WindowId,
        /// The size of a frame.
        size: PixelSize,
        /// Bytes per row: those of the pixels, and none after them.
        stride: Stride,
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
    /// The server does not read a buffer any more, so the presenter may write to it again. Answers one
    /// [`ClientMessage::Flush`](crate::ClientMessage::Flush).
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
    /// A window of a presenter's process does not exist in the server: it was released, or the Mach connection that owned
    /// it went away, or the presenter named a window the server never had. The render server is also told so of a window that
    /// has no layer context (any more). The presenter, which cannot see the window
    /// go (that happens over Mach, inside Apple's SkyLight), drops everything it keeps for `wid` and stops sending it.
    WindowGone {
        /// The window.
        wid: WindowId,
    },
    /// Answers [`ClientMessage::Screenshot`](crate::ClientMessage::Screenshot): the size of the image that was written.
    Screenshot(Result<PixelSize, ScreenshotError>),
    /// Answers [`ClientMessage::WindowList`](crate::ClientMessage::WindowList): how many windows are in the list that was
    /// written.
    WindowList(Result<u32, ScreenshotError>),
    /// Which layer context fills a window, and how to draw it. The render server is sent this for every window that has one
    /// when it attaches, and again when the context, the size of a frame or the scale changes.
    ///
    /// The context may be one that the render server does not have yet: its app tells the two servers of it separately.
    WindowLayerContext {
        /// The window.
        wid: WindowId,
        /// The context.
        context: ContextId,
        /// The size that a frame must have now. Empty while the window takes none, because it has no extent.
        size: PixelSize,
        /// Pixels of a frame per point of the window.
        scale: PixelScale,
    },
}

impl ServerMessage {
    /// How many descriptors the message comes with ([`send_with_descriptors`](crate::send_with_descriptors)).
    #[must_use]
    pub const fn descriptors(&self) -> usize {
        match self {
            Self::WindowBuffers { .. } => BUFFERS_PER_WINDOW,
            _ => 0,
        }
    }
}
