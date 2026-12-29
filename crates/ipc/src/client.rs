//! Messages to WindowServer.

use serde::{Deserialize, Serialize};
use sugarplum_models::{
    BufferId, FrameNumber, MessageId, Pid, PixelSize, PortKind, Rows, ScreenshotFlags, Seq,
    WindowId,
};

use crate::mach::FrontAppOutcome;

/// A message to WindowServer from the Mach relay, an app's readback library, the render server or one of the harness's tools.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// This connection is the **presenter** of a process: it draws the windows that process's Mach connections made (Apple's
    /// SkyLight owns the windows; a small library in the app reads its layers back). Not an app: no registration, activation or
    /// events. After it the connection may send [`RequestBuffers`](Self::RequestBuffers) and [`Flush`](Self::Flush) for the
    /// windows of that process, and nothing else. A connection presents once, for one process, and a process has one
    /// presenter; the presenter goes with the process's last Mach connection. Answered with
    /// [`PresenterAttached`](crate::ServerMessage::PresenterAttached) or
    /// [`PresenterRefused`](crate::ServerMessage::PresenterRefused). An attached presenter is then sent the answers to those
    /// two messages, and [`WindowGone`](crate::ServerMessage::WindowGone) for each window that goes.
    Present {
        /// The process it presents for, which must be the one that opened the socket.
        pid: Pid,
    },
    /// Ask for shared buffers to draw a window that the connection presents. Answered with
    /// [`WindowBuffers`](crate::ServerMessage::WindowBuffers), with
    /// [`BuffersRefused`](crate::ServerMessage::BuffersRefused), or with
    /// [`WindowGone`](crate::ServerMessage::WindowGone) for a window that does not exist.
    ///
    /// The buffers replace the pair the window has, which the server drops at once. A refused request changes nothing.
    RequestBuffers {
        /// The window.
        wid: WindowId,
        /// The size of a frame, which has to be the size in pixels that the server expects of the window now.
        size: PixelSize,
    },
    /// Show the frame that the presenter wrote to a buffer. From here on the buffer is the server's, and the presenter must
    /// not write to it until [`BufferReleased`](crate::ServerMessage::BufferReleased) gives it back. If it does, only the
    /// pixels of its own window are spoiled.
    ///
    /// Every one that names a live buffer is answered with exactly one `BufferReleased`. A buffer is live from its
    /// [`WindowBuffers`](crate::ServerMessage::WindowBuffers) until the server drops the pair. One that names a dropped
    /// buffer, which it can if it crossed the message that says so, is ignored. So the presenter forgets what it presented in
    /// buffers that are [dropped](crate::ServerMessage::BuffersDropped) or replaced by a new pair, and presents the window
    /// again. One for a window that does not exist is answered with [`WindowGone`](crate::ServerMessage::WindowGone).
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
    /// A Mach message the relay received on one of its ports.
    MachRequest {
        /// The process that sent it.
        pid: Pid,
        /// Names the reply. `None` if the message had no reply port.
        token: Option<Seq>,
        /// The kind of port it arrived on.
        port: PortKind,
        /// The message's `msgh_id`.
        msgh_id: MessageId,
        /// The message and its out-of-line blob, see [`mach`](crate::mach).
        #[serde(with = "serde_bytes")]
        payload: Vec<u8>,
    },
    /// The answer to [`ServerMessage::MachMemoryRead`](crate::ServerMessage::MachMemoryRead), from the relay.
    MachMemoryData {
        /// The read this answers.
        token: Seq,
        /// The bytes, or `None` if the read was out of bounds.
        #[serde(with = "serde_bytes")]
        bytes: Option<Vec<u8>>,
    },
    /// The answer to [`ServerMessage::MachFrontApp`](crate::ServerMessage::MachFrontApp), from the relay.
    MachFrontAppReported {
        /// The report this answers.
        token: Seq,
        /// What became of it.
        outcome: FrontAppOutcome,
    },
    /// Save the desktop to a PNG file. Answered with [`ServerMessage::Screenshot`](crate::ServerMessage::Screenshot). A tool
    /// sends one request on a connection.
    Screenshot {
        /// The file's name.
        name: String,
        /// What to include.
        flags: ScreenshotFlags,
    },
    /// Save the window list (stacking order, front to back) to a JSON file next to the screenshots. Answered with
    /// [`ServerMessage::WindowList`](crate::ServerMessage::WindowList).
    WindowList {
        /// The file's name.
        name: String,
    },
    /// This connection is the presenter of the **render server**, the process that draws the layers of all apps
    /// (`com.apple.CARenderServer`): it draws every window that has a layer context, whichever process owns it. Answered as a
    /// [`Present`](Self::Present) is. WindowServer refuses it unless it was started to have a render server, and while it has
    /// one already.
    ///
    /// After it the connection may send [`RequestBuffers`](Self::RequestBuffers) and [`Flush`](Self::Flush) for those windows,
    /// and nothing else. A window without a layer context is answered with
    /// [`WindowGone`](crate::ServerMessage::WindowGone), like one that does not exist. It is told of the windows with
    /// [`WindowLayerContext`](crate::ServerMessage::WindowLayerContext).
    ///
    /// Nothing checks yet who sends it: any process that can open the socket could draw the windows of the others
    /// (SugarplumProject/sugarplum#254).
    PresentLayerContexts,
}
