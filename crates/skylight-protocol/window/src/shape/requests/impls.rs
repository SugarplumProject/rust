//! The requests about the shape of a window that are decoded by hand.

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;
use zerocopy::little_endian::U32;

use super::{SetWindowCornerMask, ShapeWindow};

impl RequestMessage for ShapeWindow {
    const ID: MessageId = MessageId(29442);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 2)?;
        let window = body.value()?;
        let unknown_72 = body.value()?;
        let unknown_76 = body.value()?;
        let shape = body.region(1)?;
        let _second = body.region(1)?;
        body.finish()?;
        Ok(Self {
            window,
            shape: Region::decode(shape).map_err(|_| MigError::BadArguments)?,
            unknown_72,
            unknown_76,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(self.window)
            .value(self.unknown_72)
            .value(self.unknown_76)
            .counted_region(&self.shape.encode(), 1)
            .counted_region(&[], 1)
            .build()
    }
}

impl SetWindowCornerMask {
    /// How long the parameters are: three words and four doubles.
    const PARAMETERS: usize = 3 * size_of::<U32>() + 4 * size_of::<f64>();
}

impl RequestMessage for SetWindowCornerMask {
    const ID: MessageId = MessageId(29227);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let window = body.value()?;
        let mask = body.region(1)?.to_vec();
        let parameters = body.fixed::<[u8; Self::PARAMETERS]>()?.to_vec();
        body.finish()?;
        Ok(Self {
            window,
            parameters,
            mask,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(self.window)
            .counted_region(&self.mask, 1)
            .body(&self.parameters)
            .build()
    }
}
