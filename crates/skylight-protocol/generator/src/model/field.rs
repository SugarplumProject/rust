//! A field of a message, of a structure or of a format.

use skylight_idl::ast::{FieldType, Front, Integer, NoneValue, PortKind, Shape, Text as Written};
use skylight_idl::definitions::{AllSeen, SeenValues as Values};
use skylight_idl::layout::{ItemType, OnWire};
use skylight_idl::source::Span;
use skylight_idl::value::Value;
use skylight_idl::words::{AttributeWord, Evidence, GenericType, NumberType, Right, Word};

use super::Said;
use super::places::Site;
use crate::problem::Problem;
use crate::text::{Place, Text};

/// A field. Its own name is that of the definition, and never Rust's.
#[derive(Clone, Debug)]
pub(crate) struct Field<'a> {
    pub(crate) name: String,
    /// Its type, with what is between the `<` and the `>`. A port has none, and neither has one that is another layout.
    pub(crate) ty: Option<ItemType<'a>>,
    /// The name of its type, or the word for a number, `Bool`, `bytes`, `str` or a port. One that is another layout has none.
    pub(crate) kind: &'a str,
    pub(crate) at: At,
    pub(crate) wire: Wire,
    /// Whether another field says how many there are.
    pub(crate) is_list: bool,
    /// How many there are in a row, if that is written, even if it is one.
    pub(crate) times: Option<u64>,
    pub(crate) is_big_endian: bool,
    /// The field whose size or number this one has.
    pub(crate) counts: Option<&'a str>,
    /// Whether it has the bytes of that field, and not how many items there are.
    pub(crate) is_size: bool,
    /// The most that it can have.
    pub(crate) max: Option<i128>,
    /// The number that means that there is none.
    pub(crate) none: Option<Said<&'a NoneValue>>,
    pub(crate) meaning: Meaning,
    pub(crate) note: Option<Text>,
    pub(crate) evidence: Said<Evidence>,
    /// Whether its values are shown in hexadecimal.
    pub(crate) is_hex: bool,
    pub(crate) seen: Option<Seen<'a>>,
}

/// Where a field is: at an offset, plus the length of what is in front of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct At {
    pub(crate) offset: u64,
    pub(crate) after: Vec<After>,
}

/// So many bytes for each item that another field counts.
#[derive(Clone, Debug)]
pub(crate) struct After {
    pub(crate) count: String,
    pub(crate) each: u64,
    pub(crate) is_padded: bool,
}

/// What a field or a type is on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wire {
    Port(Right),
    /// The descriptor of memory.
    Memory,
    Text,
    /// Bytes whose size another field has.
    Bytes,
    /// Numbers.
    Numbers(OnWire),
    /// In words that nothing here reads, such as `bplist00`.
    Word(String),
    /// Nothing that the layout knows, as for bytes in a format.
    Unknown,
}

/// What the text of a field says, or of a value.
#[derive(Clone, Debug)]
pub(crate) enum Meaning {
    Known(Text),
    /// What is not known, or nothing.
    Unknown(Text),
    /// Who doesn't read it.
    Ignored(Text),
    /// Its name and its type say it.
    Untold,
}

/// What a field had in the recordings.
#[derive(Clone, Debug)]
pub(crate) struct Seen<'a> {
    pub(crate) values: Said<SeenValues<'a>>,
    /// Whether there can be more different values than their number says.
    pub(crate) at_least: Option<Place>,
    /// How many samples have memory that was not saved.
    pub(crate) not_saved: Option<Said<u64>>,
}

/// Each value and how often it was there, or how many different ones.
#[derive(Clone, Debug)]
pub(crate) enum SeenValues<'a> {
    Each(Vec<(&'a Value, u64)>),
    Distinct(u64),
}

impl<'a> Seen<'a> {
    pub(super) fn new(seen: AllSeen<'a>, span: Span, site: &mut Site<'a, '_>) -> Self {
        let AllSeen { values, not_saved } = seen;
        let (values, at_least) = match values {
            Values::Each(values) => {
                let values = site.said("values", SeenValues::Each(values), span);
                (values, None)
            }
            Values::Distinct { number, at_least } => {
                let values = site.said("distinct", SeenValues::Distinct(number), span);
                (values, at_least.then(|| site.place("at_least", span)))
            }
        };
        Self {
            values,
            at_least,
            not_saved: (not_saved > 0).then(|| site.said("not_saved", not_saved, span)),
        }
    }
}

impl Meaning {
    /// The text of a field or a value, as what its attributes say that it is.
    pub(super) fn new(front: &Front, span: Span, site: &mut Site<'_, '_>) -> Self {
        let text = |key: &str, site: &mut Site<'_, '_>| match &front.text {
            Some(text) => site.text(key, text),
            None => site.words(key, "", span),
        };
        if front.is_unknown() {
            Self::Unknown(text("unknown", site))
        } else if front.is_ignored() {
            Self::Ignored(text("ignored", site))
        } else if front.text.is_some() {
            Self::Known(text("meaning", site))
        } else {
            Self::Untold
        }
    }
}

/// The name of a type, or the word for one that has no definition.
pub(super) fn word_of<'a>(ty: &ItemType<'a>) -> &'a str {
    match ty {
        ItemType::Number(number) => number.word(),
        ItemType::Bool(_) => GenericType::Bool.word(),
        ItemType::Plain(plain) => plain.word(),
        ItemType::Named(name) | ItemType::With(name, _) => name,
    }
}

/// What the type of a field says about it.
#[derive(Clone, Debug, Default)]
pub(super) struct Typed<'a> {
    pub(super) ty: Option<ItemType<'a>>,
    pub(super) kind: &'a str,
    pub(super) is_list: bool,
    pub(super) times: Option<&'a Integer>,
    pub(super) is_big_endian: bool,
    pub(super) counts: Option<&'a str>,
    pub(super) is_size: bool,
    /// The other layout that it is.
    pub(super) repeats: Option<&'a Written>,
}

impl<'a> Typed<'a> {
    pub(super) fn new(ty: &'a FieldType) -> Self {
        /// A number, which says how large another field is.
        fn counting(field: &str, is_size: bool) -> Typed<'_> {
            let number = ItemType::Number(NumberType::U32);
            Typed {
                kind: word_of(&number),
                ty: Some(number),
                counts: Some(field),
                is_size,
                ..Typed::default()
            }
        }

        match ty {
            FieldType::Inline(shape) | FieldType::Memory(shape) => Self::of_shape(shape),
            // What comes with it is in the part of the layout.
            FieldType::Port { kind, right: _ } => Self {
                kind: match kind {
                    PortKind::Port => "port",
                    PortKind::MemoryEntry => "memory entry",
                    PortKind::Semaphore => "semaphore",
                },
                ..Self::default()
            },
            FieldType::SizeOf(field) => counting(&field.value, true),
            FieldType::CountOf(field) => counting(&field.value, false),
            FieldType::Layout(title) => Self {
                repeats: Some(title),
                ..Self::default()
            },
        }
    }

    fn of_shape(shape: &'a Shape) -> Self {
        let (element, times, is_list) = match shape {
            Shape::One(element) => (element, None, false),
            Shape::Times(element, times) => (element, Some(times), false),
            Shape::List(element) => (element, None, true),
        };
        let ty = ItemType::of(&element.name);
        Self {
            kind: word_of(&ty),
            ty: Some(ty),
            is_list,
            times,
            is_big_endian: element.big_endian,
            ..Self::default()
        }
    }

    pub(super) fn times(&self, site: &Site<'_, '_>) -> Result<Option<u64>, Problem> {
        let times = self.times.map(|times| {
            u64::try_from(times.value).map_err(|_| {
                site.problem(
                    times.span,
                    format!("{} is no number of fields", times.spelling),
                )
            })
        });
        times.transpose()
    }
}

/// The attributes that a field of a message, of a structure and of a format can have. `tally` is for the tool that counts, and
/// `plain` for the one that checks that a number has a type.
pub(super) const OF_A_FIELD: &[AttributeWord] = &[
    AttributeWord::Unknown,
    AttributeWord::Ignored,
    AttributeWord::Hex,
    AttributeWord::Tally,
    AttributeWord::Plain,
    AttributeWord::Max,
    AttributeWord::None,
    AttributeWord::Note,
];

impl Field<'_> {
    /// The most that a text, a list or bytes can have. That of the last two is at their count, which is in the same message.
    pub(crate) fn most(&self, message: &[Self]) -> Option<i128> {
        self.max.or_else(|| self.counter(message)?.max)
    }

    /// The field that has its size or its number.
    pub(crate) fn counter<'m>(&self, message: &'m [Self]) -> Option<&'m Self> {
        let mut all = message.iter();
        all.find(|other| other.counts == Some(&self.name))
    }

    /// Its type as the definition writes it.
    pub(crate) fn type_in_words(&self) -> String {
        let ty = self.ty.as_ref();
        ty.map_or_else(|| self.kind.to_owned(), ToString::to_string)
    }

    /// Whether it is a descriptor, which is in front of the other fields.
    pub(crate) const fn is_port(&self) -> bool {
        matches!(self.wire, Wire::Port(_))
    }

    pub(crate) fn is_memory(&self) -> bool {
        self.wire == Wire::Memory
    }
}
