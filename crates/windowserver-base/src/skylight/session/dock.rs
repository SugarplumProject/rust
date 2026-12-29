//! Where the Dock is.

use sugarplum_skylight_protocol::session::{
    DockFrame, GetDockRectWithReason, GetDockRectWithReasonReply, SetDockRectWithReason,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::{Backings, DockPlace};

impl Handler for GetDockRectWithReason {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let DockPlace {
            rect,
            reason,
            orientation,
        } = cx.server.dock_place();
        Ok(GetDockRectWithReasonReply {
            dock: DockFrame {
                frame: rect,
                reason,
                orientation,
            },
        })
    }
}

/// Kept until the connection closes. As on Big Sur, any client may say where the Dock is.
impl Handler for SetDockRectWithReason {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let DockFrame {
            frame: rect,
            reason,
            orientation,
        } = self.dock;
        tracing::info!(
            cid = cx.client.0,
            ?rect,
            ?reason,
            ?orientation,
            "Dock place"
        );
        let place = DockPlace {
            rect,
            reason,
            orientation,
        };
        cx.server.set_dock_place(cx.client, place);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_skylight_protocol::routine::ReplyMessage;

    use super::*;
    use crate::skylight::request::tests::{ask, new_client, sender, server};

    #[test]
    fn the_dock_and_session_answers_come_from_the_servers_state() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let dock = server.dock_place();
        let reply = ask(&mut server, client, sender(30, 2), &GetDockRectWithReason);
        let expected = ReplyMessage::encode(&GetDockRectWithReasonReply {
            dock: DockFrame {
                frame: dock.rect,
                reason: dock.reason,
                orientation: dock.orientation,
            },
        });
        assert_eq!(reply, expected);
    }
}
