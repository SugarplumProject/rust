//! The presenter: the render server, which publishes frames of the windows that show a layer context, whichever process they
//! are of, on a socket of its own ([`Hello::RenderServer`](sugarplum_ipc::Hello::RenderServer)).

use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_models::{ConnectionId, RowBytes, WindowId};

use crate::{Backings, Delivery, Outgoing, Window, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// The window `wid`, if it is one that the render server draws.
    fn presented_window(&self, wid: WindowId) -> Option<WindowKey> {
        let window = self.find_window(wid).filter(|win| win.shows_layers());
        window.map(Window::key)
    }

    /// Handle a request for buffers, or a frame, of a window that the render server draws.
    pub(crate) fn presenter_message(
        &mut self,
        client: ConnectionId,
        message: FromRenderServer,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        let (FromRenderServer::RequestBuffers { wid, .. } | FromRenderServer::Flush { wid, .. }) =
            message;
        let Some(key) = self.presented_window(wid) else {
            // Answered, not ignored: the presenter cannot see a window go, and without the answer it would ask for ever.
            tracing::debug!(wid = wid.0, "presenter named an unknown window");
            fx.send(client, ToRenderServer::WindowGone { wid });
            return fx;
        };
        match message {
            FromRenderServer::RequestBuffers { wid, size } => {
                match self.make_buffers(client, key, size) {
                    Some((pair, descriptors)) => {
                        let message = ToRenderServer::WindowBuffers {
                            wid,
                            size,
                            stride: RowBytes::packed(size.width),
                            buffers: pair.ids,
                        };
                        fx.deliveries.push(Delivery {
                            to: client,
                            message: message.into(),
                            descriptors: descriptors.into(),
                        });
                    }
                    None => fx.send(client, ToRenderServer::BuffersRefused { wid, size }),
                }
            }
            FromRenderServer::Flush {
                wid,
                buffer,
                frame,
                rows,
            } => {
                let Some(taken) = self.take_buffer(key, buffer, frame, rows, &mut fx) else {
                    tracing::debug!(
                        wid = wid.0,
                        %buffer,
                        "frame in a buffer that the window does not have ignored"
                    );
                    return fx;
                };
                fx.redraw = taken;
                let released = ToRenderServer::BufferReleased {
                    wid,
                    buffer,
                    frame,
                    taken,
                };
                fx.send(client, released);
            }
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
