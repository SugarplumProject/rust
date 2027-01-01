//! Messages from WindowServer.

use serde::{Deserialize, Serialize};
use sugarplum_models::{
    BufferId, FrameNumber, MemoryAccess, PixelSize, PortHandle, ProcessSerialNumber, RowBytes,
    ScreenshotError, Seq, WindowId, WindowLayers,
};

/// How many shared buffers a window has: the render server draws the next frame into one while the server may still read the
/// other.
pub const BUFFERS_PER_WINDOW: usize = 2;

/// A message from WindowServer to a client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    /// The sender of a [`ClientMessage::PresentLayerContexts`](crate::ClientMessage::PresentLayerContexts) is now the presenter,
    /// which draws the windows that show layer contexts.
    PresenterAttached,
    /// The sender of a [`ClientMessage::PresentLayerContexts`](crate::ClientMessage::PresentLayerContexts) is not the presenter:
    /// it is not the program that WindowServer trusts, or there is one already.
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
    /// Ask LaunchServices what kind of app this is, on the relay's control socket. The relay answers each request with
    /// [`ClientMessage::MachAppTypeReported`](crate::ClientMessage::MachAppTypeReported), also if it has said the same before,
    /// but not if LaunchServices can't say. It looks again when LaunchServices says that some type changed, and with each
    /// [`MachFrontApp`](Self::MachFrontApp), and reports the types that changed: with a front app that of the app in front before
    /// it answers, and those of the others after that. A dormant app in front gets its type back. An app that LaunchServices
    /// can't tell the type of then is only looked at again when it is in front.
    MachAppType {
        /// The app.
        psn: ProcessSerialNumber,
    },
    /// The shared buffers for a window, in answer to a [`ClientMessage::RequestBuffers`](crate::ClientMessage::RequestBuffers).
    /// The message comes with one descriptor for each buffer, in the same order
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
    /// A window shows no layer context (any more), or does not exist in the server: it was released, or the Mach connection that
    /// owned it went away, or the presenter named a window the server never had. The presenter, which cannot see that (it
    /// happens over Mach, inside Apple's SkyLight), drops everything it keeps for `wid` and stops sending it.
    WindowGone {
        /// The window.
        wid: WindowId,
    },
    /// Answers [`ClientMessage::Screenshot`](crate::ClientMessage::Screenshot): the size of the image that was written.
    Screenshot(Result<PixelSize, ScreenshotError>),
    /// Answers [`ClientMessage::WindowList`](crate::ClientMessage::WindowList): how many windows are in the list that was
    /// written.
    WindowList(Result<u32, ScreenshotError>),
    /// Which layer contexts a window shows, and how to draw them. The render server is sent this for every window that shows one
    /// when it attaches, and again when anything in it changes.
    ///
    /// A context may be one that the render server does not have yet: its app tells the two servers of it separately.
    WindowLayers(WindowLayers),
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
