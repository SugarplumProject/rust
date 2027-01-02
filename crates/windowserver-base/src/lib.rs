//! WindowServer without its I/O: what Apple's SkyLight asks for, the state it is about (windows, stacking, Spaces, pointer,
//! keyboard, menu bar and client sessions), and what the clients are told.
//!
//! The caller owns the sockets, the shared-memory mappings, the clock and the screen. It gives [`WindowServer`] each message
//! of a client and each input, and carries out the [`Outgoing`] that comes back.
//!
//! A request is answered by a handler, which changes the session with operations: typed methods that note what happened as
//! `Event`s. Some changes of a window that no app is told of, such as of its surfaces, it makes on the `Scene` directly. Once
//! an operation is over, `WindowServer::tell_clients` turns its events into messages, and once the whole message is handled,
//! `WindowServer::tell_render_server` tells the render server what it has to draw differently.

#![forbid(unsafe_code)]

/// Log something at `warn` if it is the first of its kind, or else at `debug`.
macro_rules! warn_if_first {
    ($first:expr, $($rest:tt)+) => {
        if $first {
            tracing::warn!($($rest)+);
        } else {
            tracing::debug!($($rest)+);
        }
    };
}

/// Log a warning a peer can trigger: the first of each kind on a connection at `warn`, the repeats at `debug`.
macro_rules! peer_warn {
    ($server:expr, $client:expr, $kind:literal, $($rest:tt)+) => {
        warn_if_first!($server.connections.first_warning($client, $kind), $($rest)+)
    };
}

mod background;
mod backing;
mod color_spaces;
mod connection;
mod cursors;
mod display_description;
mod event;
mod event_queue;
mod event_taps;
mod focus;
mod front_report;
mod hot_keys;
mod input;
mod key_focus;
pub mod limits;
mod memory;
mod menu_bar;
mod message;
mod operations;
mod outgoing;
mod pointer;
mod presenter;
mod roles;
mod scene;
mod scroll;
mod scroll_gesture;
mod server;
mod session;
mod shared_buffers;
mod skylight;
mod spaces;
mod status_items;
mod structural_regions;
mod told_layers;
mod tools;
mod window_list;

pub use backing::Backings;
pub use connection::{AppConnection, Application, Peer, ServiceRequest};
pub use event_taps::EventTap;
pub use front_report::FRONT_REPORT_TIMEOUT;
pub use input::{Hotkey, Input, is_modifier};
pub use menu_bar::MenuBarView;
pub use message::{FromClient, ToClient};
pub use operations::DockPlace;
pub use outgoing::{Delivery, Outgoing};
pub use scene::{
    CornerMask, SizeConstraints, Surface, SurfaceContent, SurfaceState, Window, WindowAttributes,
    WindowKey, WindowTransform,
};
pub use scroll::{FixedLines, Line, Scroll, ScrollPhase, ScrollReport, Scroller, WheelStep};
pub use server::{Config, FADE_STEP, WindowServer};
pub use structural_regions::StructuralRegion;
pub use tools::{FileName, ScreenshotRequest, WindowListRequest};

pub(crate) use background::BackgroundRegion;
pub(crate) use event::Event;
pub(crate) use input::{HitStart, InputAction, InputEvent};
pub(crate) use key_focus::{KeyFocusEvent, KeyFocusHolder, KeyFocusNotice};
pub(crate) use spaces::{ManagedDisplay, SpaceRecord};
