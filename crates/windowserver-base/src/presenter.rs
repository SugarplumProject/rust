//! The presenter: the render server, which publishes frames of the windows that show a layer context, whichever process they
//! are of, on a socket of its own (`ClientMessage::PresentLayerContexts`).

use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{ConnectionId, RowBytes, WindowId};

use crate::{Backings, Delivery, Outgoing, Peer, Window, WindowKey, WindowServer};

/// Why a client does not become the presenter of the windows that show a layer context. The harness looks for these texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
enum RenderServerRefusal {
    #[error("it is not this session's render server")]
    Impostor,
    #[error("it is an app")]
    App,
    #[error("a render server is attached already")]
    Second,
}

impl<B: Backings> WindowServer<B> {
    /// Whether `client` may become the presenter of the windows that show a layer context: only the program that the transport
    /// found to be the session's render server, once, and one at a time.
    fn check_render_server(&self, client: ConnectionId) -> Result<(), RenderServerRefusal> {
        if !matches!(self.connections.peer_of(client), Peer::RenderServer(_)) {
            return Err(RenderServerRefusal::Impostor);
        }
        if self.pid_of(client).is_some() {
            return Err(RenderServerRefusal::App);
        }
        if self.connections.render_server().is_some() {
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
            connection.is_render_server = true;
        }
        tracing::info!(cid = client.0, ?peer, "render server attached");
        fx.send(client, ServerMessage::PresenterAttached);
        fx
    }

    /// The window `wid`, if it is one that the render server draws.
    fn presented_window(&self, wid: WindowId) -> Option<WindowKey> {
        let window = self.find_window(wid).filter(|win| win.shows_layers());
        window.map(Window::key)
    }

    /// What the render server may send: requests for buffers and frames of the windows it presents, and nothing else.
    pub(crate) fn presenter_message(
        &mut self,
        client: ConnectionId,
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
                "presenter message refused"
            );
            return fx;
        };
        let Some(key) = self.presented_window(wid) else {
            // Answered, not ignored: the presenter cannot see a window go, and without the answer it would ask for ever.
            tracing::debug!(wid = wid.0, "presenter named an unknown window");
            fx.send(client, ServerMessage::WindowGone { wid });
            return fx;
        };
        if let ClientMessage::RequestBuffers { wid, size } = message {
            match self.make_buffers(client, key, size) {
                Some((pair, descriptors)) => fx.deliveries.push(Delivery {
                    to: client,
                    message: ServerMessage::WindowBuffers {
                        wid,
                        size,
                        stride: RowBytes::packed(size.width),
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
            let Some(taken) = self.take_buffer(key, buffer, frame, rows, &mut fx) else {
                tracing::debug!(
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
}
