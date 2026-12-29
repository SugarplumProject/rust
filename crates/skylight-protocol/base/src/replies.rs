//! The replies that routines of several groups have in common: a status alone, or with some words, a boolean or an
//! out-of-line array, and no reply at all ([`NoReply`]).

use std::marker::PhantomData;

use sugarplum_models::ReturnCode;
use zerocopy::little_endian::U32;

use crate::body::{ReplyReader, Words};
use crate::layout::{FieldLayout, ReplyLayout, Shape};
use crate::message::{Message, MessageBuilder, MigError, status_reply};
use crate::routine::{Reply, ReplyMessage, RequestMessage};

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

/// A routine whose reply is a status and a fixed number of words. The number is stated here and in the request's declaration,
/// as the `N` of its [`WordsReply`]. If the two differ, making the reply does not compile.
pub trait WordsRoutine: RequestMessage {
    /// How many words follow the status in the reply.
    const REPLY_WORDS: usize;
}

/// The reply of the routines that return a status and `N` words, for the request `R`, where `N` is the routine's own
/// ([`WordsRoutine::REPLY_WORDS`]).
///
/// - **Layout:** 36 bytes and 4 for each word: a status and the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordsReply<R: WordsRoutine, const N: usize> {
    /// The words after the status.
    pub words: [u32; N],
    request: PhantomData<R>,
}

impl<R: WordsRoutine, const N: usize> WordsReply<R, N> {
    /// A reply with these words; `N` must be the routine's [`WordsRoutine::REPLY_WORDS`], which is checked when this compiles.
    #[must_use]
    pub const fn new(words: [u32; N]) -> Self {
        const { assert!(N == R::REPLY_WORDS) };
        Self {
            words,
            request: PhantomData,
        }
    }
}

impl<R: WordsRoutine, const N: usize> ReplyMessage for WordsReply<R, N> {
    type Request = R;
    const LAYOUT: Option<&'static [FieldLayout]> = Some(&[
        FieldLayout::STATUS,
        FieldLayout::unnamed(Shape::Fixed(<[u32; N]>::RUNS)),
    ]);

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(R::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .fixed(&self.words.map(U32::new))
            .build()
    }

    fn decode(message: &Message<'_>) -> Option<Result<Self, MigError>> {
        let layout = Self::LAYOUT?;
        Some(ReplyReader::read(message, layout, |reply| {
            reply.body.value().map(Self::new)
        }))
    }
}

/// A routine whose reply is an out-of-line array and a count ([`ArrayReply`]). Big Sur counts bytes in some of
/// these replies and elements in others, so each routine states its own unit.
pub trait ArrayRoutine: RequestMessage {
    /// What the array is: a [`PropertyList`](crate::formats::plist::PropertyList), a type over one, or `Vec<u8>` for any other format,
    /// encoded.
    type Array: AsRef<[u8]> + From<Vec<u8>>;
    /// How many bytes of the array one unit of the reply's count stands for: 1 where the count is the byte length, the size
    /// of an element where it is the number of elements.
    const BYTES_PER_COUNT: usize;
}

/// The reply of the routines that return an out-of-line array.
///
/// - **Layout:** 56 bytes, complex: one out-of-line descriptor, the NDR record and the array's length in the routine's
///   own unit ([`ArrayRoutine::BYTES_PER_COUNT`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayReply<R: ArrayRoutine> {
    /// The array, possibly empty.
    pub array: R::Array,
}

impl<R: ArrayRoutine> ArrayReply<R> {
    /// A reply with this array.
    #[must_use]
    pub const fn new(array: R::Array) -> Self {
        Self { array }
    }
}

impl<R: ArrayRoutine> ReplyMessage for ArrayReply<R> {
    type Request = R;
    const LAYOUT: Option<&'static [FieldLayout]> = Some(&[FieldLayout::unnamed(Shape::Memory {
        unit: R::BYTES_PER_COUNT,
    })]);

    fn encode(&self) -> Vec<u8> {
        let bytes = self.array.as_ref();
        MessageBuilder::reply_to(R::ID)
            .region(bytes)
            .ndr()
            .value((bytes.len() / R::BYTES_PER_COUNT) as u32)
            .build()
    }

    fn decode(message: &Message<'_>) -> Option<Result<Self, MigError>> {
        let layout = Self::LAYOUT?;
        Some(ReplyReader::read(message, layout, |reply| {
            let array = reply.body.region(R::BYTES_PER_COUNT)?;
            Ok(Self::new(array.to_vec().into()))
        }))
    }
}
