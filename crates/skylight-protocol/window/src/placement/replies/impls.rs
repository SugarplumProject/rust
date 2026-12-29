//! How the hand-written replies about the place of a window are encoded, and what the routines' replies are made of.

use sugarplum_models::{DesktopRect, ReturnCode};
use sugarplum_skylight_protocol_base::body::{Field, double_rect};
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::{WordsReply, WordsRoutine};
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};
use zerocopy::IntoBytes;
use zerocopy::little_endian::F64;

use super::{GetWindowSnappingRects2Reply, MovementGroupReply, SnappingRect, WindowTransformReply};
use crate::helpers::window_ids_reply;
use crate::{GetWindowMovementGroup, GetWindowSnappingRects2, GetWindowTransform};

impl ReplyMessage for WindowTransformReply {
    type Request = GetWindowTransform;

    fn encode(&self) -> Vec<u8> {
        let (options, numbers) = match self {
            Self::Main(transform) => (0, transform.to_array()),
            Self::Stored { options, transform } => (*options, transform.to_array()),
        };
        let [a, b, c, d, tx, ty] = numbers.map(Field::word);
        ReplyMessage::encode(&WordsReply::<GetWindowTransform, 7>::new([
            options, a, b, c, d, tx, ty,
        ]))
    }
}

impl GetWindowSnappingRects2Reply {
    /// The reply to `request`, which holds as many of `rects` and `displays` as the request has room for.
    #[must_use]
    pub fn new(
        request: &GetWindowSnappingRects2,
        mut rects: Vec<SnappingRect>,
        mut displays: Vec<DesktopRect>,
        frame: Option<DesktopRect>,
    ) -> Self {
        let limit = |max: u64, most: usize| usize::try_from(max).map_or(most, |max| max.min(most));
        let (all_rectangles, all_displays) = (rects.len() as u64, displays.len() as u64);
        rects.truncate(limit(request.max_rectangles, Self::MAX_RECTANGLES));
        displays.truncate(limit(request.max_displays, Self::MAX_DISPLAYS));
        Self {
            rects,
            all_rectangles,
            displays,
            all_displays,
            frame,
        }
    }
}

impl ReplyMessage for GetWindowSnappingRects2Reply {
    type Request = GetWindowSnappingRects2;

    fn encode(&self) -> Vec<u8> {
        let rects: Vec<_> = self
            .rects
            .iter()
            .map(|snap| double_rect(snap.rect))
            .collect();
        let edges: Vec<_> = self.rects.iter().map(|snap| snap.edges.bits()).collect();
        let displays: Vec<_> = self.displays.iter().copied().map(double_rect).collect();
        let frame = self
            .frame
            .map_or([F64::from_bytes([0xff; 8]); 4], double_rect);
        MessageBuilder::reply_to(GetWindowSnappingRects2::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(rects.len() as u32)
            .body(rects.as_bytes())
            .list(&edges)
            .value(self.all_rectangles)
            .value(displays.len() as u32)
            .body(displays.as_bytes())
            .value(self.all_displays)
            .fixed(&frame)
            .build()
    }
}

impl ReplyMessage for MovementGroupReply {
    type Request = GetWindowMovementGroup;

    fn encode(&self) -> Vec<u8> {
        window_ids_reply::<GetWindowMovementGroup>(&self.windows)
    }
}

impl WordsRoutine for GetWindowTransform {
    const REPLY_WORDS: usize = 7;
}
