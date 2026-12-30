//! Presenters: a process's readback library, which publishes frames of the process's windows on a socket of its own
//! (`ClientMessage::Present`), and the render server, which does so for the windows of every process that show a layer context
//! (`ClientMessage::PresentLayerContexts`).

use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{ConnectionId, Pid, Stride, WindowId};

use crate::connection::PresentsFor;
use crate::{Backings, Delivery, Outgoing, Peer, Window, WindowKey, WindowServer};

/// Why a client does not become the presenter of the windows that show a layer context. The harness looks for these texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
enum RenderServerRefusal {
    #[error("it is not this session's render server")]
    Impostor,
    #[error("it is an app or a presenter already")]
    Taken,
    #[error("a render server is attached already")]
    Second,
}

impl<B: Backings> WindowServer<B> {
    /// Make `client` the presenter of process `pid`'s windows. Refused (and the connection left as it is) unless that
    /// process opened the socket and has a connection, `client` is neither registered as an app nor already a presenter (a
    /// presenter is bound once, to one pid), and no other connection presents for that process.
    pub(crate) fn attach_presenter(&mut self, client: ConnectionId, pid: Pid) -> Outgoing {
        let mut fx = Outgoing::default();
        let peer = self.connections.peer_of(client).pid();
        if pid != Pid::default()
            && peer == Some(pid)
            && self.is_connected(pid)
            && self.pid_of(client).is_none()
            && self.connections.presents_for(client).is_none()
            && self
                .connections
                .presenter_of(PresentsFor::Process(pid))
                .is_none()
            && let Some(connection) = self.connections.get_mut(client)
        {
            connection.presents_for = Some(PresentsFor::Process(pid));
            tracing::info!(cid = client.0, pid = pid.0, "presenter attached");
            let display = self.display();
            fx.send(client, ServerMessage::PresenterAttached { display });
        } else {
            peer_warn!(
                self,
                client,
                "presenter refused",
                cid = client.0,
                pid = pid.0,
                peer = ?peer.map(|peer| peer.0),
                "presenter refused"
            );
            fx.send(client, ServerMessage::PresenterRefused);
        }
        fx
    }

    /// Whether `client` may become the presenter of the windows that show a layer context: only the program that the transport
    /// found to be the session's render server, once, and one at a time.
    fn check_render_server(&self, client: ConnectionId) -> Result<(), RenderServerRefusal> {
        let connections = &self.connections;
        if !matches!(connections.peer_of(client), Peer::RenderServer(_)) {
            return Err(RenderServerRefusal::Impostor);
        }
        if self.pid_of(client).is_some() || connections.presents_for(client).is_some() {
            return Err(RenderServerRefusal::Taken);
        }
        if connections
            .presenter_of(PresentsFor::LayerContexts)
            .is_some()
        {
            return Err(RenderServerRefusal::Second);
        }
        Ok(())
    }

    /// Make `client` the presenter of the windows that show a layer context. [`Self::tell_render_server`] then tells it of
    /// those there are. If it may not be that, the connection is left as it is.
    pub(crate) fn attach_render_server(&mut self, client: ConnectionId) -> Outgoing {
        let mut fx = Outgoing::default();
        let peer = self.connections.peer_of(client).pid().map(|peer| peer.0);
        if let Err(reason) = self.check_render_server(client) {
            peer_warn!(
                self,
                client,
                "render server refused",
                cid = client.0,
                ?peer,
                %reason,
                "render server refused"
            );
            fx.send(client, ServerMessage::PresenterRefused);
            return fx;
        }
        if let Some(connection) = self.connections.get_mut(client) {
            connection.presents_for = Some(PresentsFor::LayerContexts);
        }
        tracing::info!(cid = client.0, ?peer, "render server attached");
        let display = self.display();
        fx.send(client, ServerMessage::PresenterAttached { display });
        fx
    }

    /// The window `wid` that a presenter draws, if there is one.
    fn presented_window(&self, presenting: PresentsFor, wid: WindowId) -> Option<WindowKey> {
        let window = match presenting {
            PresentsFor::Process(pid) => self.window((pid, wid)),
            PresentsFor::LayerContexts => self.find_window(wid).filter(|win| win.shows_layers()),
        };
        window.map(Window::key)
    }

    /// What a presenter may send: requests for buffers and frames of the windows it presents, and nothing else.
    pub(crate) fn presenter_message(
        &mut self,
        client: ConnectionId,
        presenting: PresentsFor,
        message: ClientMessage,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        let (ClientMessage::RequestBuffers { wid, .. } | ClientMessage::Flush { wid, .. }) =
            message
        else {
            peer_warn!(
                self,
                client,
                "presenter message refused",
                cid = client.0,
                ?presenting,
                "presenter message refused"
            );
            return fx;
        };
        let Some(key) = self.presented_window(presenting, wid) else {
            // Answered, not ignored: the presenter cannot see a window go, and without the answer it would ask for ever.
            tracing::debug!(
                ?presenting,
                wid = wid.0,
                "presenter named an unknown window"
            );
            fx.send(client, ServerMessage::WindowGone { wid });
            return fx;
        };
        if let ClientMessage::RequestBuffers { wid, size } = message {
            match self.make_buffers(client, key, size, &mut fx) {
                Some((pair, descriptors)) => fx.deliveries.push(Delivery {
                    to: client,
                    message: ServerMessage::WindowBuffers {
                        wid,
                        size,
                        stride: Stride::packed(size.width),
                        buffers: pair.ids,
                    },
                    descriptors: descriptors.into(),
                }),
                None => fx.send(client, ServerMessage::BuffersRefused { wid, size }),
            }
            return fx;
        }
        if let ClientMessage::Flush {
            wid,
            buffer,
            frame,
            rows,
        } = message
        {
            let Some(taken) = self.take_buffer(client, key, buffer, frame, rows, &mut fx) else {
                tracing::debug!(
                    ?presenting,
                    wid = wid.0,
                    %buffer,
                    "frame in a buffer that the window does not have ignored"
                );
                return fx;
            };
            fx.redraw = taken;
            let released = ServerMessage::BufferReleased {
                wid,
                buffer,
                frame,
                taken,
            };
            fx.send(client, released);
        }
        fx
    }

    /// The render server's connection closed. An app connects to the render server once, so one that is started later would
    /// not have the layers of the apps that are open: the session is over.
    pub(crate) fn render_server_left(client: ConnectionId, fx: &mut Outgoing) {
        // The harness looks for both texts.
        tracing::info!(cid = client.0, "render server left");
        tracing::error!("the render server stopped: ending the session");
        fx.render_server_gone = true;
    }

    /// `client` presents the windows of process `pid` no more. They still show their last frames, but what their Mach clients
    /// flush counts again, and the shared buffers go: a presenter that attaches later asks for new ones.
    pub(crate) fn presenter_left(&mut self, client: ConnectionId, pid: Pid) {
        self.client_backing_presenter_left(client, pid);
        let buffers = self.shared_buffers.forget_presenter(client);
        self.drop_buffers(buffers);
    }

    /// The last connection of process `pid` closed, so nothing presents for it any more.
    pub(crate) fn detach_presenter(&mut self, pid: Pid) {
        let Some(presenter) = self.connections.presenter_of(PresentsFor::Process(pid)) else {
            return;
        };
        self.presenter_left(presenter, pid);
        if let Some(connection) = self.connections.get_mut(presenter) {
            connection.presents_for = None;
        }
    }
}
