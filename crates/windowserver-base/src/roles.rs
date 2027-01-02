//! Which kind of client a connection is, as its [`Hello`] says, and who may be that.
//!
//! What the relay and the render server send is believed: the relay says for which process it speaks, and the render server draws the
//! windows of every app. So each is accepted only from the process that the transport found to be that program. The tools are for
//! everyone who can open the socket, which is the session's user: a tool can save pictures of the desktop and the list of its
//! windows in the folder for them, and change nothing.

use std::collections::VecDeque;

use sugarplum_ipc::Hello;
use sugarplum_ipc::relay::ToRelay;
use sugarplum_ipc::render_server::ToRenderServer;
use sugarplum_models::ConnectionId;

use crate::limits::MAX_REMEMBERED_REFUSALS;
use crate::{Backings, Outgoing, Peer, WindowServer};

/// Why a connection does not become what it says it is. The harness looks for these texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RoleRefusal {
    #[error("it is not this session's Mach relay")]
    NotTheRelay,
    #[error("it is not this session's render server")]
    NotTheRenderServer,
    #[error("a render server is attached already")]
    SecondRenderServer,
}

/// The refusals that were logged as a warning. A refused program can connect again as often as it likes, so they are remembered
/// across connections.
#[derive(Default)]
pub(crate) struct Refusals {
    /// The latest, oldest first.
    warned: VecDeque<(Peer, RoleRefusal)>,
}

impl Refusals {
    /// Whether this process was not refused for this reason before, as far as is remembered. It is from now on.
    fn is_first(&mut self, peer: Peer, reason: RoleRefusal) -> bool {
        let refusal = (peer, reason);
        if self.warned.contains(&refusal) {
            return false;
        }
        if self.warned.len() == MAX_REMEMBERED_REFUSALS {
            self.warned.pop_front();
        }
        self.warned.push_back(refusal);
        true
    }
}

impl<B: Backings> WindowServer<B> {
    /// Make `client` what it says it is, if it may be that.
    fn take_role(&mut self, client: ConnectionId, role: Hello) -> Result<(), RoleRefusal> {
        let peer = self.connections.peer_of(client);
        match role {
            Hello::Relay if !matches!(peer, Peer::Relay(_)) => Err(RoleRefusal::NotTheRelay),
            Hello::RenderServer if !matches!(peer, Peer::RenderServer(_)) => {
                Err(RoleRefusal::NotTheRenderServer)
            }
            // An app connects to the render server once, so a second one would not have the layers of all apps.
            Hello::RenderServer if self.connections.render_server().is_some() => {
                Err(RoleRefusal::SecondRenderServer)
            }
            Hello::Relay | Hello::RenderServer | Hello::Tool => {
                self.connections.set_role(client, role);
                Ok(())
            }
        }
    }

    /// Handle a client's hello. One that may not be what it says is told so, and is to be closed.
    pub(crate) fn hello(&mut self, client: ConnectionId, hello: Hello) -> Outgoing {
        let mut fx = Outgoing::default();
        let opener = self.connections.peer_of(client);
        let peer = opener.pid().map(|peer| peer.0);
        // The relay has a connection for each of an app's, so only the first is worth a line in the log.
        let has_relay = self.connections.has_relay();
        let outcome = self.take_role(client, hello);
        if let Err(reason) = outcome {
            let program = match reason {
                RoleRefusal::NotTheRelay => "Mach relay",
                RoleRefusal::NotTheRenderServer | RoleRefusal::SecondRenderServer => {
                    "render server"
                }
            };
            warn_if_first!(
                self.refusals.is_first(opener, reason),
                cid = client.0,
                ?peer,
                %reason,
                "{program} refused"
            );
            fx.close = Some(client);
        }
        match (hello, outcome) {
            (Hello::Relay, Ok(())) if has_relay => {
                tracing::debug!(cid = client.0, ?peer, "Mach relay connection");
            }
            (Hello::Relay, Ok(())) => tracing::info!(cid = client.0, ?peer, "Mach relay attached"),
            (Hello::Relay, Err(_)) => fx.send(client, ToRelay::Refused),
            (Hello::RenderServer, Ok(())) => {
                tracing::info!(cid = client.0, ?peer, "render server attached");
                // `tell_render_server` then tells it of the windows that it is to draw.
                fx.send(client, ToRenderServer::Attached);
            }
            (Hello::RenderServer, Err(_)) => fx.send(client, ToRenderServer::Refused),
            (Hello::Tool, _) => {}
        }
        fx
    }

    /// Do nothing with a message that is not for the client's kind, and have it closed. The transport reads only messages of the
    /// kind that the client said it is, so this is one that came after the client was refused, or a mistake of the caller.
    pub(crate) fn refuse_message(&mut self, client: ConnectionId) -> Outgoing {
        peer_warn!(
            self,
            client,
            "message refused",
            cid = client.0,
            role = ?self.connections.role_of(client),
            "message that this client may not send refused"
        );
        Outgoing {
            close: Some(client),
            ..Outgoing::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::Pid;

    use super::*;

    #[test]
    fn a_refusal_is_new_once_for_each_process_and_reason_until_it_is_forgotten() {
        use RoleRefusal::{NotTheRelay, NotTheRenderServer};
        let mut refusals = Refusals::default();
        let process = |pid| Peer::Process(Pid(pid));
        for (peer, reason) in [
            (process(1), NotTheRelay),
            (process(1), NotTheRenderServer),
            (process(2), NotTheRelay),
            (Peer::Unknown, NotTheRelay),
        ] {
            assert!(refusals.is_first(peer, reason));
            assert!(!refusals.is_first(peer, reason));
        }
        // It keeps a fixed number of them, and the oldest goes first.
        for pid in 3..3 + MAX_REMEMBERED_REFUSALS as u32 {
            assert!(refusals.is_first(process(pid), NotTheRelay));
        }
        assert_eq!(refusals.warned.len(), MAX_REMEMBERED_REFUSALS);
        assert!(!refusals.is_first(process(3), NotTheRelay));
        assert!(refusals.is_first(process(1), NotTheRelay));
    }
}
