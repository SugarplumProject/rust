//! The backing request that is decoded by hand.

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::replies::NoReply;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::FlushRegion;

impl RequestMessage for FlushRegion {
    const ID: MessageId = MessageId(29281);
    type Reply = NoReply;

    /// Bytes that are not a region flush nothing, so they are refused (status 1000, which a request without a reply port is
    /// never sent).
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let window = body.value()?;
        let bytes = body.region(1)?;
        body.finish()?;
        let region = (!bytes.is_empty())
            .then(|| Region::decode(bytes))
            .transpose()
            .map_err(|_| MigError::CgFailure)?;
        Ok(Self { window, region })
    }

    fn encode(&self) -> Vec<u8> {
        let bytes = self.region.as_ref().map_or_else(Vec::new, Region::encode);
        MessageBuilder::request(Self::ID)
            .ndr()
            .value(self.window)
            .counted_region(&bytes, 1)
            .build()
    }
}
