//! Why the server stops, and the exit status that says so.

use calloop::signals::Signal;

/// The exit status if the render server stopped. An error ends the server with 1, and wrong arguments with 2.
const RENDER_SERVER_GONE: u8 = 4;

/// Why the event loop was stopped, other than by an error. `Display` gives the text in the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
pub enum ExitReason {
    /// A signal asked for it.
    #[display("{_0:?}")]
    Signal(Signal),
    /// The user pressed the shortcut for it.
    #[display("ctrl-alt-backspace")]
    Shortcut,
    /// The user closed the nested compositor's window.
    #[display("window closed")]
    Closed,
    /// The render server is gone ([`Outgoing::render_server_gone`](sugarplum_windowserver_base::Outgoing::render_server_gone)).
    #[display("render server gone")]
    RenderServerGone,
}

impl ExitReason {
    /// The exit status of the program.
    pub const fn status(self) -> u8 {
        match self {
            Self::Signal(_) | Self::Shortcut | Self::Closed => 0,
            Self::RenderServerGone => RENDER_SERVER_GONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_session_that_ended_by_itself_is_a_failure() {
        for (reason, text, status) in [
            (ExitReason::Signal(Signal::SIGTERM), "SIGTERM", 0),
            (ExitReason::Shortcut, "ctrl-alt-backspace", 0),
            (ExitReason::Closed, "window closed", 0),
            (ExitReason::RenderServerGone, "render server gone", 4),
        ] {
            assert_eq!(
                (reason.to_string().as_str(), reason.status()),
                (text, status)
            );
        }
    }
}
