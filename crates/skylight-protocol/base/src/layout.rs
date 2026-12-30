//! What a message has on the wire, as constants: the name of each field, and what it takes there.
//!
//! A [`Codec`](crate::body::Codec) and a [`Words`](crate::body::Words) type state it next to the functions that read and
//! write the field, and `request!`, `reply!` and `calls!` put a message's together, so a field without a layout does not
//! compile. The tests in `meta/tests/definitions/` compare them with the definitions of the `skylight-protocol`
//! repository. Nothing in the server reads them, except for the number of descriptors and the sizes that are worked out when
//! this compiles.

use sugarplum_models::MessageId;

use crate::message::{Disposition, HEADER_LEN, NdrRecord};
use crate::routine::{Reply, RequestMessage};

/// Bytes of a word, to which every field of a body is padded.
const WORD: usize = 4;

/// A kind of number on the wire. All are little-endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Number {
    /// One byte, such as a flag.
    U8,
    /// Two bytes.
    U16,
    /// A word.
    U32,
    /// A word with a sign.
    I32,
    /// A word that is a fraction.
    F32,
    /// Two words, the low one first.
    U64,
    /// Two words that are a fraction, the low one first. They are not aligned.
    F64,
}

impl Number {
    /// How many bytes it has, without the padding after it.
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::U64 | Self::F64 => 8,
        }
    }

    /// Its name in Rust, which is also the one in the definitions.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::F32 => "f32",
            Self::U64 => "u64",
            Self::F64 => "f64",
        }
    }
}

/// The same number a few times in a row, padded to whole words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// The number.
    pub number: Number,
    /// How many there are.
    pub times: usize,
}

impl Run {
    /// One number.
    #[must_use]
    pub const fn one(number: Number) -> Self {
        Self { number, times: 1 }
    }

    /// Numbers of a word each.
    ///
    /// # Panics
    ///
    /// Panics, which is an error when this compiles, if the number is not a word: each would have padding of its own.
    #[must_use]
    pub const fn of_words(number: Number, times: usize) -> Self {
        assert!(number.size() == WORD, "each value takes a whole word");
        Self { number, times }
    }
}

/// How many words these numbers take, with the padding after each run.
#[must_use]
pub const fn words(runs: &[Run]) -> usize {
    let mut words = 0;
    let mut index = 0;
    while index < runs.len() {
        words += (runs[index].number.size() * runs[index].times).div_ceil(WORD);
        index += 1;
    }
    words
}

/// The numbers of a structure with these fields, as its [`Words`](crate::body::Words) has them. `N` is how many there are, which
/// [`count_in`] says.
///
/// # Panics
///
/// Panics, which is an error when this compiles, if a field varies in length, or if `N` is another number.
#[must_use]
pub const fn runs_in<const N: usize>(fields: &[Shape]) -> [Run; N] {
    let mut all = [Run::one(Number::U32); N];
    let (mut filled, mut index) = (0, 0);
    while index < fields.len() {
        let Shape::Fixed(runs) = fields[index] else {
            panic!("a field of a structure is a fixed number of words");
        };
        let mut run = 0;
        while run < runs.len() {
            all[filled] = runs[run];
            filled += 1;
            run += 1;
        }
        index += 1;
    }
    assert!(filled == N, "it has another number of runs");
    all
}

/// How many [`Run`]s these fields have.
#[must_use]
pub const fn count_in(fields: &[Shape]) -> usize {
    let (mut count, mut index) = (0, 0);
    while index < fields.len() {
        if let Shape::Fixed(runs) = fields[index] {
            count += runs.len();
        }
        index += 1;
    }
    count
}

/// What a field takes on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// These numbers.
    Fixed(&'static [Run]),
    /// An inline string: an offset word, a count and as many bytes, padded to a word.
    Text {
        /// The most bytes it can have, with its NUL.
        max: usize,
    },
    /// Inline bytes: a count and as many bytes, padded to a word.
    Bytes {
        /// The most there can be.
        max: usize,
    },
    /// An inline list: a count and as many items.
    List {
        /// The numbers of one item.
        item: &'static [Run],
        /// The most items there can be.
        max: usize,
    },
    /// Out-of-line memory: a descriptor, and a count in the body.
    Memory {
        /// How many bytes one unit of the count stands for.
        unit: usize,
    },
    /// A port: a descriptor, and nothing in the body.
    Port(Disposition),
}

impl Shape {
    /// How many out-of-line regions it has.
    #[must_use]
    pub const fn regions(self) -> usize {
        matches!(self, Self::Memory { .. }) as usize
    }
}

/// One field of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldLayout {
    /// Its name in the type, or `None` if it has none of its own, as in a reply that several routines share.
    pub name: Option<&'static str>,
    /// What it takes.
    pub shape: Shape,
}

impl FieldLayout {
    /// The status in front of the results of a simple reply.
    pub const STATUS: Self = Self::named("status", Shape::Fixed(&[Run::one(Number::I32)]));

    /// A field with a name.
    #[must_use]
    pub const fn named(name: &'static str, shape: Shape) -> Self {
        Self {
            name: Some(name),
            shape,
        }
    }

    /// A field without a name of its own.
    #[must_use]
    pub const fn unnamed(shape: Shape) -> Self {
        Self { name: None, shape }
    }
}

/// The size of a message with these fields, in which everything that varies in length is empty.
#[must_use]
pub const fn least_size(fields: &[FieldLayout]) -> usize {
    let (mut descriptors, mut body) = (0, 0);
    let mut index = 0;
    while index < fields.len() {
        match fields[index].shape {
            Shape::Fixed(runs) => body += WORD * words(runs),
            Shape::Text { .. } => body += 2 * WORD,
            Shape::Bytes { .. } | Shape::List { .. } => body += WORD,
            Shape::Memory { .. } => {
                descriptors += 16;
                body += WORD;
            }
            Shape::Port(_) => descriptors += 12,
        }
        index += 1;
    }
    if descriptors > 0 {
        // The number of descriptors.
        descriptors += WORD;
    }
    if body > 0 {
        body += size_of::<NdrRecord>();
    }
    HEADER_LEN + descriptors + body
}

/// The size of a message with these fields, in which everything that varies in length is as long as it can be.
#[must_use]
pub const fn most_size(fields: &[FieldLayout]) -> usize {
    let mut size = least_size(fields);
    let mut index = 0;
    while index < fields.len() {
        size += match fields[index].shape {
            Shape::Text { max } | Shape::Bytes { max } => max.next_multiple_of(WORD),
            Shape::List { item, max } => WORD * words(item) * max,
            Shape::Fixed(_) | Shape::Memory { .. } | Shape::Port(_) => 0,
        };
        index += 1;
    }
    size
}

/// What a routine sends back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyLayout {
    /// Nothing, not even a status.
    None,
    /// A reply with these fields, the status among them.
    Fields(&'static [FieldLayout]),
}

/// What the messages of a routine have on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoutineLayout {
    /// The request's message id.
    pub id: MessageId,
    /// The name of the request's type.
    pub name: &'static str,
    /// The request's fields, or `None` if it is decoded by hand.
    pub request: Option<&'static [FieldLayout]>,
    /// The reply.
    pub reply: ReplyLayout,
}

impl RoutineLayout {
    /// The layout of the routine with the request `R`, whose type is called `name`.
    #[must_use]
    pub const fn of<R: RequestMessage>(name: &'static str) -> Self {
        Self {
            id: R::ID,
            name,
            request: R::LAYOUT,
            reply: <R::Reply as Reply<R>>::REPLY_LAYOUT,
        }
    }
}
