//! What the server has the compositor do after a call.

use std::os::fd::OwnedFd;

use sugarplum_models::ConnectionId;

use crate::{Event, Hotkey, ScreenshotRequest, ToClient, WindowListRequest};

/// A message to put on a client's socket.
#[derive(Debug)]
pub struct Delivery {
    /// The receiving connection.
    pub to: ConnectionId,
    /// The message.
    pub message: ToClient,
    /// The descriptors that the message comes with ([`ToClient::descriptors`]).
    pub descriptors: Vec<OwnedFd>,
}

impl Delivery {
    /// A message that comes with no descriptors, as all do but
    /// [`WindowBuffers`](sugarplum_ipc::render_server::ToRenderServer::WindowBuffers).
    pub(crate) fn new(to: ConnectionId, message: impl Into<ToClient>) -> Self {
        Self {
            to,
            message: message.into(),
            descriptors: Vec::new(),
        }
    }
}

/// What the caller has to do after a call.
#[derive(Debug, Default)]
#[must_use = "the messages in it have not been sent yet"]
pub struct Outgoing {
    /// What happened that no client was told of yet, in order. Empty in what a public method returns.
    pub(crate) events: Vec<Event>,
    /// Messages to send, in order.
    pub deliveries: Vec<Delivery>,
    /// Screenshots to take, then to send the [answer](ScreenshotRequest::answer) of.
    pub screenshots: Vec<ScreenshotRequest>,
    /// Window lists to write to files, then to send the [answer](WindowListRequest::answer) of.
    pub window_lists: Vec<WindowListRequest>,
    /// What is on screen changed.
    pub redraw: bool,
    /// How many bytes of window contents were copied out of a shared buffer. The caller bounds with it what it does for one
    /// client at a time.
    pub copied: usize,
    /// The pointer moved, which only matters to a caller that draws the cursor.
    pub moved: bool,
    /// A compositor shortcut was pressed.
    pub hotkey: Option<Hotkey>,
    /// The render server is gone, and the session ends with it: an app never connects to another one, so nothing would draw
    /// its windows any more. The caller ends the program.
    pub render_server_gone: bool,
    /// The client that the message came from may not send it. The caller handles nothing else that this client sent, writes the
    /// messages that are queued for it, so that it learns why, and then closes its connection.
    pub close: Option<ConnectionId>,
}

impl Outgoing {
    /// Add a message.
    pub(crate) fn send(&mut self, to: ConnectionId, message: impl Into<ToClient>) {
        self.deliveries.push(Delivery::new(to, message));
    }
}
