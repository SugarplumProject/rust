//! The routines of the connection handshake: what the client needs to get a connection and ask who it is.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message
//! WindowServer received and built) and the disassembly of the server stubs and client stubs in
//! SkyLight 20G1443. Every type says which fields are understood. How that is known is in the book, or here for
//! a request that has a type of our own.

#![forbid(unsafe_code)]

mod replies;
mod requests;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

use sugarplum_skylight_protocol_base::wire;

pub use _generated::*;
pub use replies::*;
pub use requests::*;

wire!(newtype Field: ServerVersion);

#[cfg(test)]
mod tests;
