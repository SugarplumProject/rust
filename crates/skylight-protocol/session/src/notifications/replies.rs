//! The replies to the requests about notifications.

mod impls;

use sugarplum_models::ReturnCode;

use super::ProcessNotificationMask;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/notifications/generated/SetNotificationsReply.txt"))]
/// With another status than 0 the reply has no word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetNotificationsReply {
    /// The status, 0 or an `OSStatus`.
    pub status: ReturnCode,
    /// The connection's word after the request.
    pub bits: ProcessNotificationMask,
}
