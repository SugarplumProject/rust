//! What WindowServer and its clients send each other on its socket. There are three kinds of clients, and each has a module with the
//! messages to and from it: the Mach [`relay`], the [render server](render_server) and the harness's [tools](tool), which are
//! subcommands of WindowServer itself. Every connection begins with a [`Hello`], which says which of them it is.
//!
//! On the stream a message is its length, a little-endian `u32`, and that many bytes of [`postcard`]: see [`encode`] and
//! [`MessageDecoder`]. The bytes follow from the types. Reordering the variants of a message type or the fields of one, or changing a
//! type in one, changes the format. Nothing on the stream says which format it is, because both ends always come from the same build,
//! nor which type a message has: that follows from the hello. Input that does not decode therefore ends the connection.
//!
//! One message, [`WindowBuffers`](render_server::ToRenderServer::WindowBuffers), comes with file descriptors. Only the render server
//! receives it, with a [`ServerStream`].

#![forbid(unsafe_code)]

mod descriptors;
mod hello;
pub mod relay;
pub mod render_server;
mod stream;
pub mod tool;

pub use descriptors::{Received, ServerStream, send_with_descriptors};
pub use hello::Hello;
pub use stream::{DecodeError, MAX_MESSAGE_LEN, MessageDecoder, encode};
