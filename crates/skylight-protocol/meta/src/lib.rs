//! Big Sur WindowServer's Mach (MIG) protocol: message layouts, the server's routine table, request
//! validation, and typed requests and replies for the routines that are decoded so far.
//!
//! The parts are crates of their own, one for each group of routines and `sugarplum-skylight-protocol-base` for what they
//! share. This crate has them all under the names below and adds [`request`], so what needs more than one group depends
//! on this one.
//!
//! Apple's SkyLight talks to WindowServer with MIG messages: a request id picks a routine, and the stub in
//! WindowServer checks the request's size and shape before it runs. This crate has no I/O and no state.
//!
//! - [`message`]: the layout of a forwarded Mach message (header, descriptors, NDR record), a builder for
//!   one, and the 36-byte MIG error reply.
//! - [`body`]: the fields of a message body: a reader that follows the stubs' rules and the matching methods of the
//!   message builder, and the codecs that lay out a request's fields.
//! - [`fields`] and [`replies`]: the types of fields and the replies that several of the groups below use.
//! - [`layout`]: what each message has on the wire, as constants, which `tests/definitions/` compares with the
//!   definitions of the `skylight-protocol` repository.
//! - [`routine`]: the 656 routines of the Big Sur `20G1443` server (generated from
//!   `skylight-protocol/20G1443.tsv`), which port kind serves which subsystem, and the generic size and
//!   shape check every stub makes.
//! - [`handshake`]: the typed requests and replies of the connection handshake, with their layouts.
//! - [`session`]: the typed session-port routines (notification interests, applications, the front process, the Dock's place,
//!   devices, and the questions answered from state).
//! - [`displays`]: the typed questions about the displays, and the seed of their configuration. [`displays::display_state`]
//!   is the state of the displays `GetDisplaySystemState` returns.
//! - [`shmem`]: the routines that return the shared pages Apple's client maps.
//! - [`window`]: the typed window routines (creation, shape, level, tags, properties, ordering, window lists).
//! - [`menu_bar`]: the typed routines about the menu bar: `SetMenuBars`, an app's own, and the questions about the bar.
//! - [`connection`]: the typed connection-level routines (events, hot keys, cursors, structural regions, properties,
//!   color spaces). [`connection::event_stream`] is the event stream `GetPortStreamOutofline` returns (events
//!   and notifications as typed records).
//! - [`spaces`]: the typed routines about Spaces and managed displays, and the list of a Space's windows.
//! - [`status_bar`]: the typed questions about the status items in the menu bar.
//! - [`transaction`]: `TransactionCommitAsync`, `TransactionCommitSync` and the packed list of operations in it.
//! - [`surface`]: the routines of a window's surfaces, the layers of a window that show something of their own.
//! - [`backing`]: the routines of a window's backing (the memory a client draws into, and what it flushes).
//! - [`formats`]: the data formats that messages of several of these groups carry:
//!   - [`formats::plist`]: [`PropertyList`](formats::plist::PropertyList), the bytes of a binary property list, read and written by the
//!     `plist` crate within a size limit.
//!   - [`formats::region`]: the serialized region format and a typed [`Region`](formats::region::Region).
//! - [`request`]: [`request::decode`], which validates a request and returns it typed.
//!
//! # How to read the documentation
//!
//! What has no Rust type here is described only in the book, such as the
//! [shared pages](https://sugarplumproject.github.io/macos-internals/reference/formats/shared-pages.html), the
//! [order in which a client connects](https://sugarplumproject.github.io/macos-internals/reference/formats/sequences.html) and some of the
//! [types](https://sugarplumproject.github.io/macos-internals/reference/types.html). The documentation links there.
//!
//! The documentation of the requests, the replies, their fields, the shared types and the formats is generated from the definitions of the
//! [`skylight-protocol`](https://github.com/SugarplumProject/skylight-protocol) repository, and says what Apple's WindowServer
//! does. The word after a statement is how we know it:
//!
//! - *(recorded)*: seen on the Big Sur reference VM.
//! - *(binary)*: read from Apple's binary.
//! - *(run)*: seen in one of our runs, on Darling.
//! - *(inferred)*: our conclusion, not checked. A meaning taken only from a routine's name is inferred.
//! - *(public)*: said by Apple's public headers.
//!
//! It covers the meaning before it. Offsets, types, the values seen and the sample counts come from the recordings.
//!
//! "At 36" is an offset in the message, which starts with its header. **Samples** counts the requests in each recording, which
//! [`recordings.toml`](https://github.com/SugarplumProject/skylight-protocol/blob/main/definitions/recordings.toml) describes,
//! and "Seen" the values that a field had in all of them. An example has the values of the fields by the names that they have
//! here, and then the bytes: those of the message with its header, in which the port names and the addresses are 0, and those of
//! its memory. "…" stands for what is left out or was not saved. What our server does with a routine is in the
//! [book](https://sugarplumproject.github.io/macos-internals/reference/overview.html).
//!
//! How the messages reach the server (ports become handles, out-of-line memory a blob) is the relay's
//! envelope, in `sugarplum-ipc`. The message layouts here are the envelope's payload.

#![forbid(unsafe_code)]

pub use sugarplum_models::{MessageId, WindowId};
pub use sugarplum_skylight_protocol_backing as backing;
pub use sugarplum_skylight_protocol_base::{
    body, fields, formats, layout, message, replies, routine,
};
pub use sugarplum_skylight_protocol_connection as connection;
pub use sugarplum_skylight_protocol_displays as displays;
pub use sugarplum_skylight_protocol_handshake as handshake;
pub use sugarplum_skylight_protocol_menu_bar as menu_bar;
pub use sugarplum_skylight_protocol_session as session;
pub use sugarplum_skylight_protocol_shmem as shmem;
pub use sugarplum_skylight_protocol_spaces as spaces;
pub use sugarplum_skylight_protocol_status_bar as status_bar;
pub use sugarplum_skylight_protocol_surface as surface;
pub use sugarplum_skylight_protocol_transaction as transaction;
pub use sugarplum_skylight_protocol_window as window;

pub mod request;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}
