//! How the session port reply is encoded, and the version the server answers by default.

use sugarplum_models::PortHandle;
use sugarplum_skylight_protocol_base::message::{Disposition, MessageBuilder};
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::{GetCoreGraphicsServerVersionReply, GetSessionPortReply};
use crate::ServerVersion;
use crate::requests::GetSessionPort;

impl ReplyMessage for GetSessionPortReply {
    type Request = GetSessionPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetSessionPort::ID)
            .port(PortHandle::SESSION, Disposition::MakeSend)
            .build()
    }
}

impl Default for GetCoreGraphicsServerVersionReply {
    fn default() -> Self {
        Self {
            version: ServerVersion(600),
            unknown_52: 0,
            unknown_56: 1,
        }
    }
}
