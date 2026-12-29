//! The surface requests that are decoded by hand.

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::{BindSurface, ShapeSurfaceInline};
use crate::SurfaceContent;

impl RequestMessage for BindSurface {
    const ID: MessageId = MessageId(29293);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::new(message)?;
        let window = body.value()?;
        let surface = body.value()?;
        let kind = body.value()?;
        let unknown_44 = body.value()?;
        let id = body.value()?;
        body.finish()?;
        Ok(Self {
            window,
            surface,
            content: SurfaceContent::from_words(kind, id),
            unknown_44,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let (kind, id) = self.content.words();
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(self.window)
            .value(self.surface)
            .value(kind)
            .value(self.unknown_44)
            .value(id)
            .build()
    }
}

impl RequestMessage for ShapeSurfaceInline {
    const ID: MessageId = MessageId(29300);
    type Reply = ();

    /// The stub answers status 1000 for bytes that are not a region.
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::new(message)?;
        let window = body.value()?;
        let surface = body.value()?;
        let bounds = body.value()?;
        let shape = body.bytes(Self::MAX_SHAPE)?;
        body.finish()?;
        let shape = (!shape.is_empty())
            .then(|| Region::decode(shape).map_err(|_| MigError::CgFailure))
            .transpose()?;
        Ok(Self {
            window,
            surface,
            bounds,
            shape,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let shape = self.shape.as_ref().map(Region::encode);
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(self.window)
            .value(self.surface)
            .value(self.bounds)
            .bytes(&shape.unwrap_or_default())
            .build()
    }
}
