//! The messages of all kinds of clients, as the server takes and returns them. Only the message inside is on the socket: which kind
//! a connection is of follows from its [`Hello`].

use sugarplum_ipc::Hello;
use sugarplum_ipc::relay::{FromRelay, ToRelay};
use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_ipc::tool::{FromTool, ToTool};

/// A message from a client.
#[derive(Clone, Debug, PartialEq, Eq, derive_more::From)]
pub enum FromClient {
    /// The first message on a connection, which says what kind of client it is.
    Hello(Hello),
    /// A message that only the Mach relay may send.
    Relay(FromRelay),
    /// A message that only the render server may send.
    RenderServer(FromRenderServer),
    /// A message that only a tool sends.
    Tool(FromTool),
}

/// A message to a client.
#[derive(Clone, Debug, PartialEq, derive_more::From)]
pub enum ToClient {
    /// To the Mach relay.
    Relay(ToRelay),
    /// To the render server.
    RenderServer(ToRenderServer),
    /// To a tool.
    Tool(ToTool),
}

impl ToClient {
    /// How many descriptors the message comes with ([`ToRenderServer::descriptors`]).
    #[must_use]
    pub const fn descriptors(&self) -> usize {
        match self {
            Self::RenderServer(message) => message.descriptors(),
            Self::Relay(_) | Self::Tool(_) => 0,
        }
    }
}
