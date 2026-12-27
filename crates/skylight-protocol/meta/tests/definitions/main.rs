//! The types of the messages agree with the definitions in the `skylight-protocol` repository, which say what each message
//! has on the wire and hold recorded ones.
//!
//! - `requests`: every recorded request decodes, and encodes back to the bytes it arrived as.
//! - `layouts`: the fields of every request and reply are where the definition has them, take what it says, and have the name
//!   that `names` gives for the one in the definition.
//! - `replies`: every recorded reply is what the reply's type encodes from the values in it.
//!
//! The definitions are a JSON file that `SUGARPLUM_HARNESS_MIG_DEFINITIONS` names (`export`). The development shell sets it to
//! the export of the commit in `flake.lock`, and the tests fail without it. The README of this repository says how to use the
//! export of definitions that are not pushed yet.
//!
//! Two things in a type are only as good as its unit tests: in which order a `Words` type that is a structure, such as a
//! point, puts its numbers into its fields, and what a number means in Rust. The layout has the numbers of such a type, not the
//! names of its fields, and a type that reads and writes two of them in the wrong order still encodes to the same bytes. The
//! values in the export would show it, but comparing them needs the values of every type by name.
//!
//! What is not covered, and every difference that is known, is in `exceptions`, with the reason. Each test reports all that
//! is wrong at once, and also an exception that nothing needs any more.

mod exceptions;
mod export;
mod layouts;
mod names;
mod pieces;
mod replies;
mod replies_by_hand;
mod report;
mod requests;
