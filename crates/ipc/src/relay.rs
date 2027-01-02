//! The relay envelope: how Big Sur's Mach messages travel on the socket between the Mach relay (a process inside Darling that owns
//! the real ports) and WindowServer.
//!
//! The relay has one control connection, which is the one that it asks for a session port on, and one connection for each
//! WindowServer connection of an app. Each of them begins with [`Hello::Relay`](crate::Hello::Relay).
//!
//! The payload of a request or reply ([`FromRelay::Request`], [`ToRelay::Reply`]) is the Mach message from its header to the end
//! of its body, then a blob with the contents of its out-of-line regions. The relay has turned each port right into a
//! [`PortHandle`] and each out-of-line region into an offset in the blob. What the message means, and its layout, is in
//! `sugarplum-skylight-protocol`.
//!
//! A request has a token when the message had a reply port, and then the reply must carry it. A reply may name
//! [`PortHandle::SESSION`] and [`PortHandle::CONNECTION`] for the relay's own ports.
//!
//! The relay also tells LaunchServices which app is in front, because WindowServer runs outside Darling:
//! [`ToRelay::FrontApp`], answered with a [`FrontAppOutcome`]. It also asks LaunchServices what kind of app a process is:
//! [`ToRelay::AppType`], answered with [`FromRelay::AppTypeReported`].

use serde::{Deserialize, Serialize};
use sugarplum_models::{
    AppType, MemoryAccess, MessageId, Pid, PortHandle, PortKind, ProcessSerialNumber, ReturnCode,
    Seq,
};

/// The longest payload of a Mach request or reply, and the most bytes of a memory object read or written at once.
pub const MAX_PAYLOAD_LEN: usize = 16 * 1024 * 1024;

/// A message from the Mach relay to WindowServer. Each says for which process it speaks, and WindowServer believes it. That is why
/// it takes them from the session's relay only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromRelay {
    /// A Mach message the relay received on one of its ports.
    Request {
        /// The process that sent it.
        pid: Pid,
        /// Names the reply. `None` if the message had no reply port.
        token: Option<Seq>,
        /// The kind of port it arrived on.
        port: PortKind,
        /// The message's `msgh_id`.
        msgh_id: MessageId,
        /// The message and its out-of-line blob, see the [module](self).
        #[serde(with = "serde_bytes")]
        payload: Vec<u8>,
    },
    /// The answer to [`MemoryRead`](ToRelay::MemoryRead).
    MemoryData {
        /// The read this answers.
        token: Seq,
        /// The bytes, or `None` if the read was out of bounds.
        #[serde(with = "serde_bytes")]
        bytes: Option<Vec<u8>>,
    },
    /// The answer to [`FrontApp`](ToRelay::FrontApp).
    FrontAppReported {
        /// The report this answers.
        token: Seq,
        /// What became of it.
        outcome: FrontAppOutcome,
    },
    /// What kind of app a process is: the answer to [`AppType`](ToRelay::AppType), and again when the relay finds that it changed.
    AppTypeReported {
        /// The app.
        psn: ProcessSerialNumber,
        /// Its type now.
        app_type: AppType,
    },
}

/// A message from WindowServer to the Mach relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToRelay {
    /// The sender of a [`Hello::Relay`](crate::Hello::Relay) is not the session's Mach relay. WindowServer then closes the
    /// connection, and does nothing with what the sender sent after its hello. A relay that is accepted is not told, so that an
    /// app's first request does not have to wait for it.
    Refused,
    /// The answer to a [`Request`](FromRelay::Request).
    Reply {
        /// The request's token.
        token: Seq,
        /// The reply message and its out-of-line blob, see the [module](self).
        #[serde(with = "serde_bytes")]
        payload: Vec<u8>,
    },
    /// Make a memory object of `size` bytes (rounded up to pages) in the relay, filed under `handle`, which
    /// WindowServer chose with [`PortHandle::memory`]. A later [`Reply`](Self::Reply) may name the handle in a port
    /// descriptor, which gives the client a send right to the object.
    MemoryCreate {
        /// The object's handle on this connection.
        handle: PortHandle,
        /// Its size in bytes.
        size: u32,
        /// How the client may map it. The server asks for read-only for every page it fills and the client only
        /// reads.
        access: MemoryAccess,
    },
    /// Write into a memory object.
    MemoryWrite {
        /// The object.
        handle: PortHandle,
        /// Where to write.
        offset: u32,
        /// What to write.
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// Read `len` bytes at `offset` of a memory object, answered with [`MemoryData`](FromRelay::MemoryData) carrying
    /// `token`.
    MemoryRead {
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
    MemoryDestroy {
        /// The object.
        handle: PortHandle,
    },
    /// Wake a Mach client: send the bare 24-byte message with id 0 that tells it to fetch its events
    /// (`GetPortStreamOutofline`) to the send right the relay holds under `port`. `port` is the handle the
    /// client's `NewConnectionPort` named as its event port, and the relay refuses any handle that is not a
    /// send right it holds for this connection. The send never blocks: a full queue means a wakeup is already
    /// pending, and a dead port means the client is gone, so neither is an error.
    Wake {
        /// The event port's handle on this connection.
        port: PortHandle,
    },
    /// Signal the Mach semaphore whose send right the relay holds under `port`, and give the right up: the handle is
    /// consumed. A client blocks on such a semaphore until the server has done what it asked for in a one-way request
    /// (`ReenableUpdateForConnectionSync`). The relay refuses any handle that is not a send right it holds for this
    /// connection. It does not check that the right is a semaphore's: the signal then fails, and the right is given up
    /// all the same. A semaphore that is gone means the client is, so it is not an error.
    Signal {
        /// The semaphore's handle on this connection.
        port: PortHandle,
    },
    /// Tell LaunchServices that the app with this serial number is in front, on the relay's control socket. WindowServer
    /// tells it on Big Sur, but ours runs outside Darling. The relay answers every one with
    /// [`FrontAppReported`](FromRelay::FrontAppReported) carrying `token`.
    FrontApp {
        /// The app.
        psn: ProcessSerialNumber,
        /// Names the answer.
        token: Seq,
    },
    /// Ask LaunchServices what kind of app this is, on the relay's control socket. The relay answers each request with
    /// [`AppTypeReported`](FromRelay::AppTypeReported), also if it has said the same before, but not if
    /// LaunchServices can't say. It looks again when LaunchServices says that some type changed, and with each
    /// [`FrontApp`](Self::FrontApp), and reports the types that changed: with a front app that of the app in front before
    /// it answers, and those of the others after that. A dormant app in front gets its type back. An app that LaunchServices
    /// can't tell the type of then is only looked at again when it is in front.
    AppType {
        /// The app.
        psn: ProcessSerialNumber,
    },
}

/// What became of a front app report ([`ToRelay::FrontApp`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrontAppOutcome {
    /// LaunchServices was told, and this is its status: [`ReturnCode::SUCCESS`] if it took the report.
    Told(ReturnCode),
    /// A newer report came before this one was passed on, so LaunchServices was told of the newer one only.
    Superseded,
    /// LaunchServices could not be called.
    Unavailable,
}
