//! The answers to Mach requests, one request or a few at a time. The modules are named after the ones of the crate's `skylight`
//! that answer them, except `dock`, which follows Dock's connections. `menus.rs`, `events.rs` and `backing.rs` beside this
//! folder follow whole scenarios.

#[path = "../support/client.rs"]
mod client;
mod clients;
mod connection;
mod displays;
mod dock;
mod key_focus;
mod other_windows;
mod presenter;
#[path = "../support/relay.rs"]
mod relay;
mod render_server;
mod replay;
mod request;
mod session;
#[path = "../support/shared_memory.rs"]
mod shared_memory;
mod spaces;
mod status_bar;
mod support;
mod surface;
mod tools;
mod universal_owner;
mod window;
