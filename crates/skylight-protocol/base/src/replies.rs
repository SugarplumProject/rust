//! The replies that routines of several groups have in common: a status alone, or with a boolean, and no reply at all
//! ([`NoReply`]). Every other routine has a type of its own, which `reply!` declares.

use sugarplum_models::ReturnCode;

use crate::body::{ReplyReader, Words};
use crate::layout::{FieldLayout, ReplyLayout, Shape};
use crate::message::{Message, MessageBuilder, MigError, status_reply};
use crate::routine::{Reply, RequestMessage};

/// The reply of the routines that return only their status: success.
///
/// - **Layout:** 36 bytes: the status.
impl<R: RequestMessage> Reply<R> for () {
    const REPLY_LAYOUT: ReplyLayout = ReplyLayout::Fields(&[FieldLayout::STATUS]);

    fn payload(&self) -> Option<Vec<u8>> {
        Some(status_reply(R::ID, ReturnCode::SUCCESS))
    }

    fn read(message: &Message<'_>) -> Option<Result<Self, MigError>> {
        Some(ReplyReader::read(message, &[FieldLayout::STATUS], |_| {
            Ok(())
        }))
    }
}

/// The fields of a reply that is a `bool`.
const BOOLEAN: &[FieldLayout] = &[
    FieldLayout::STATUS,
    FieldLayout::unnamed(Shape::Fixed(bool::RUNS)),
];

/// The reply of the routines that return a boolean, such as `WindowIsOrderedIn`, `GetWindowHasAlpha` and
/// `PackagesEnableWindowOcclusionNotifications`.
///
/// - **Layout:** 40 bytes: a status of 0 and a one-byte boolean. The three bytes after it are 0.
impl<R: RequestMessage> Reply<R> for bool {
    const REPLY_LAYOUT: ReplyLayout = ReplyLayout::Fields(BOOLEAN);

    fn payload(&self) -> Option<Vec<u8>> {
        let reply = MessageBuilder::reply_to(R::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(*self)
            .build();
        Some(reply)
    }

    fn read(message: &Message<'_>) -> Option<Result<Self, MigError>> {
        Some(ReplyReader::read(message, BOOLEAN, |reply| {
            reply.body.value()
        }))
    }
}

/// For a routine that sends nothing back, not even a status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoReply;

impl<R> Reply<R> for NoReply {
    const REPLY_LAYOUT: ReplyLayout = ReplyLayout::None;

    fn payload(&self) -> Option<Vec<u8>> {
        None
    }

    fn read(_: &Message<'_>) -> Option<Result<Self, MigError>> {
        None
    }
}
