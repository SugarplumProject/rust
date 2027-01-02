//! The first message on a connection.

use serde::{Deserialize, Serialize};

/// What a client says first, on every connection: which kind of client it is. What it sends after that is decoded as the messages of
/// that kind, so a client can neither send another kind's messages nor say hello twice.
///
/// It is only a claim. WindowServer looks at the process that opened the socket before it accepts a relay or a render server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Hello {
    /// The Mach relay, which sends [`FromRelay`](crate::relay::FromRelay). It is accepted without an answer, or refused with
    /// [`ToRelay::Refused`](crate::relay::ToRelay::Refused).
    Relay,
    /// The render server, which sends [`FromRenderServer`](crate::render_server::FromRenderServer). It is answered with
    /// [`ToRenderServer::Attached`](crate::render_server::ToRenderServer::Attached) or
    /// [`ToRenderServer::Refused`](crate::render_server::ToRenderServer::Refused).
    RenderServer,
    /// One of the harness's tools, which sends [`FromTool`](crate::tool::FromTool). Every program may be one. The hello itself gets no
    /// answer.
    Tool,
}
