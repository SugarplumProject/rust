//! What a process in Darling needs to show windows on WindowServer: the presenter connection, the shared buffers of the
//! windows and the messages that wait to be sent.
//!
//! The user draws a window into a bitmap of its own. [`buffers::WindowBuffers`] says which rows of it are new, and copies them
//! to memory that WindowServer shares with the process, and [`presenter::Presenter`] announces them. The layer readback library
//! in each app uses this for the windows of the app, and the render server for the windows that have a layer context.

#![cfg(target_os = "macos")]
#![forbid(unsafe_code)]

pub mod buffers;
pub mod outbox;
pub mod presenter;
#[cfg(any(test, feature = "test-support"))]
#[expect(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::new_without_default,
    reason = "only tests use it, and a test fails with a panic"
)]
pub mod test_support;

use std::time::Duration;

/// How long to wait before the compositor is asked again for buffers that it refused or did not answer for, and before a
/// window is presented whole again after a frame that was not taken.
pub const RESEND_AFTER: Duration = Duration::from_millis(250);
