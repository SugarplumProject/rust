//! What waits for the writer thread.

use std::collections::VecDeque;

use sugarplum_ipc::render_server::FromRenderServer;
use sugarplum_models::{PixelSize, WindowId};

use crate::buffers::{Flush, LinkId};

/// A message for the compositor, which is good on one connection only.
#[derive(Debug)]
pub enum Outgoing {
    /// Ask for buffers of a window.
    Request {
        /// The connection.
        link: LinkId,
        /// The window.
        wid: WindowId,
        /// The size of its frames.
        size: PixelSize,
    },
    /// Announce a frame.
    Flush(Flush),
}

impl Outgoing {
    /// The connection to send it on.
    #[must_use]
    pub const fn link(&self) -> LinkId {
        match self {
            Self::Request { link, .. } => *link,
            Self::Flush(flush) => flush.link(),
        }
    }

    /// The window it is about.
    #[must_use]
    pub const fn wid(&self) -> WindowId {
        match self {
            Self::Request { wid, .. } => *wid,
            Self::Flush(flush) => flush.wid(),
        }
    }

    /// What to send.
    #[must_use]
    pub const fn message(&self) -> FromRenderServer {
        match self {
            &Self::Request { wid, size, .. } => FromRenderServer::RequestBuffers { wid, size },
            Self::Flush(flush) => flush.message(),
        }
    }
}

/// The messages of one connection that are not sent yet, in order.
///
/// Every frame is kept, because its buffer only comes back once the frame was announced. The queue stays short all the same: a
/// window has as many unanswered frames as it has buffers, and a newer request for buffers replaces its unsent older one.
#[derive(Debug, Default)]
pub struct Outbox(VecDeque<Outgoing>);

impl Outbox {
    /// Queue a message.
    pub fn push(&mut self, message: Outgoing) {
        if matches!(message, Outgoing::Request { .. })
            && let Some(unsent) = self.0.iter_mut().find(|queued| {
                matches!(queued, Outgoing::Request { .. }) && queued.wid() == message.wid()
            })
        {
            *unsent = message;
        } else {
            self.0.push_back(message);
        }
    }

    /// Take every queued message, the oldest first.
    pub fn drain(&mut self) -> Vec<Outgoing> {
        self.0.drain(..).collect()
    }

    /// Drop what is queued for a window that is gone, and its buffers with it.
    pub fn remove(&mut self, wid: WindowId) {
        self.0.retain(|queued| queued.wid() != wid);
    }

    /// Drop everything: the connection is gone.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether nothing is queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many messages are queued.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(wid: u32, side: u32) -> Outgoing {
        Outgoing::Request {
            link: LinkId(1),
            wid: WindowId(wid),
            size: PixelSize::new(side, side),
        }
    }

    /// The windows and the sides asked for.
    fn drained(outbox: &mut Outbox) -> Vec<(u32, u32)> {
        let asked = |message: &Outgoing| match message.message() {
            FromRenderServer::RequestBuffers { wid, size } => (wid.0, size.width),
            other @ FromRenderServer::Flush { .. } => panic!("{other:?}"),
        };
        outbox.drain().iter().map(asked).collect()
    }

    #[test]
    fn a_newer_request_of_a_window_replaces_its_unsent_older_one_in_place() {
        let mut outbox = Outbox::default();
        for message in [request(1, 10), request(2, 10), request(1, 20)] {
            outbox.push(message);
        }
        assert_eq!(outbox.len(), 2);
        assert_eq!(drained(&mut outbox), [(1, 20), (2, 10)]);
        assert!(outbox.is_empty());
    }

    #[test]
    fn a_removed_window_leaves_the_queue() {
        let mut outbox = Outbox::default();
        outbox.push(request(1, 10));
        outbox.push(request(2, 10));
        outbox.remove(WindowId(1));
        assert_eq!(drained(&mut outbox), [(2, 10)]);
    }
}
