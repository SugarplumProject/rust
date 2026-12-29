//! Writes the `request!` and `reply!` declarations of the `sugarplum-skylight-protocol` crates and their documentation, from the
//! definitions of the messages in the `skylight-protocol` repository.
//!
//! The build script of each crate calls `generate` and writes the files of its crate to `OUT_DIR`, where the crate includes them.
//! The program of this package writes all files for a reader, or checks that nothing is left over.
//!
//! What the definitions don't say, because it is only about Rust, is in `crates/skylight-protocol/generate.toml`, which covers the
//! groups that are listed there. There is a file for the requests and one for the replies of each subject, one with the names that
//! Rust gives to fields, for the tests in `meta/tests/definitions/`, one with the table of all routines, those with the constants of
//! `FieldId` and `EventType`, and those with the `calls!` of each crate, which decode the requests. For a message whose type is
//! written by hand there is only the documentation, as `generated/NAME.txt`, and also for the types and the formats of the
//! definitions. One that has no type in Rust is only in the book. A message, field, type or format that no setting covers is an
//! error.
//!
//! Every text that comes from the definitions knows its place there, so what no file shows is known at the end:
//! `Generated::left_over`.

#![forbid(unsafe_code)]
#![allow(dead_code, reason = "the next commits use it")]

mod context;
mod describe;
mod events;
mod fields;
mod links;
mod messages;
mod model;
mod names;
mod problem;
mod settings;
mod shared;
mod text;
mod wire;
const HEADER: &str = "// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.";
