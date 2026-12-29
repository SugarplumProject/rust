//! Presenters: a process's readback library, which publishes frames of the process's windows on a socket of its own
//! (`ClientMessage::Present`).

use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{ConnectionId, Pid, Stride};

use crate::{Backings, Delivery, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Make `client` the presenter of process `pid`'s windows. Refused (and the connection left as it is) unless that
    /// process opened the socket and has a connection, `client` is neither registered as an app nor already a presenter (a
    /// presenter is bound once, to one pid), and no other connection presents for that process.
    pub(crate) fn attach_presenter(&mut self, client: ConnectionId, pid: Pid) -> Outgoing {
        let mut fx = Outgoing::default();
        let peer = self.connections.peer_of(client);
        if pid != Pid::default()
            && peer == Some(pid)
            && self.is_connected(pid)
            && self.pid_of(client).is_none()
            && self.connections.presents_for(client).is_none()
            && self.connections.presenter_of(pid).is_none()
            && let Some(connection) = self.connections.get_mut(client)
        {
            connection.presents_for = Some(pid);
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

    /// What a presenter may send: requests for buffers and frames of its own process's windows, and nothing else.
    pub(crate) fn presenter_message(
        &mut self,
        client: ConnectionId,
        presenting: Pid,
        message: ClientMessage,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        if let ClientMessage::RequestBuffers { wid, .. } | ClientMessage::FlushBuffer { wid, .. } =
            message
            && self.window((presenting, wid)).is_none()
        {
            // Answered, not ignored: the presenter cannot see a window go, and without the answer it would ask for ever.
            tracing::debug!(
                pid = presenting.0,
                wid = wid.0,
                "presenter named an unknown window"
            );
            fx.send(client, ServerMessage::WindowGone { wid });
            return fx;
        }
        if let ClientMessage::RequestBuffers { wid, size } = message {
            match self.make_buffers(client, (presenting, wid), size) {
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
        if let ClientMessage::FlushBuffer {
            wid,
            buffer,
            frame,
            rows,
        } = message
        {
            let key = (presenting, wid);
            let Some(taken) = self.take_buffer(key, buffer, frame, rows, &mut fx) else {
                tracing::debug!(
                    pid = presenting.0,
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
            return fx;
        }
        if let ClientMessage::Flush {
            wid,
            size,
            stride,
            generation,
            frame,
        } = message
        {
            let key = (presenting, wid);
            if self.window(key).is_none() {
                // Answered, not ignored: the presenter cannot see a window go, and without the answer it would send the same
                // frame for ever.
                tracing::debug!(
                    pid = presenting.0,
                    wid = wid.0,
                    "presenter flushed an unknown window"
                );
                fx.send(client, ServerMessage::WindowGone { wid });
                return fx;
            }
            tracing::debug!(
                pid = presenting.0,
                wid = wid.0,
                width = size.width,
                height = size.height,
                stride = %stride,
                generation = generation.0,
                frame = frame.0,
                buffer = %sugarplum_paths::backing(presenting, wid).into_path_buf().display(),
                "presenter frame for a window of its process"
            );
            if self.flush_window(key, size, stride, generation, frame) {
                fx.redraw = true;
                self.client_backing_presented(key);
                // The presenter can stop sending it.
                let accepted = ServerMessage::FrameAccepted {
                    wid,
                    generation,
                    frame,
                };
                fx.send(client, accepted);
            } else {
                tracing::debug!(pid = presenting.0, "presenter frame refused");
            }
            return fx;
        }
        peer_warn!(
            self,
            client,
            "presenter message refused",
            cid = client.0,
            pid = presenting.0,
            "presenter message refused"
        );
        fx
    }

    /// Nothing presents for process `pid` any more. Its windows still show their last frames, but what its Mach clients flush
    /// counts again, and the shared buffers go: a presenter that attaches later asks for new ones.
    pub(crate) fn presenter_left(&mut self, pid: Pid) {
        self.client_backing_presenter_left(pid);
        let buffers = self.shared_buffers.forget_process(pid);
        self.drop_buffers(buffers);
    }

    /// The last connection of process `pid` closed, so nothing presents for it any more.
    pub(crate) fn detach_presenter(&mut self, pid: Pid) {
        self.presenter_left(pid);
        let presenter = self.connections.presenter_of(pid);
        if let Some(connection) = presenter.and_then(|client| self.connections.get_mut(client)) {
            connection.presents_for = None;
        }
    }
}
