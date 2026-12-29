//! A message as a list of pieces, made both from a type's layout and from its definition so that the two can be compared: a
//! piece is one number, one count, one descriptor or one field of variable length. A type can have one field where the
//! definition has two, such as a point for `x` and `y`, and none for the size of a string or of memory. Their pieces are the
//! same.
//!
//! The numbers and the rights of ports are strings here, not a `Number` and a `Disposition`: a name in the definitions that
//! Rust has none for is then reported as a difference, with all others, and does not end the test.

use skylight_idl::ast::{Field, FieldType};
use skylight_idl::layout::{
    Items, Layouts, Members, Message, PartField, Role, Types, number_size, padded,
};
use skylight_idl::words::Word;
use sugarplum_skylight_protocol::layout::{FieldLayout, Run, Shape};
use sugarplum_skylight_protocol::message::{Disposition, HEADER_LEN};

/// The bytes of a word, to which each field of a body is padded.
const WORD: usize = 4;
/// The bytes of the NDR record in front of the body.
const NDR: usize = 8;

/// The size of a message in bytes, without its out-of-line memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// Always the same.
    Fixed(usize),
    /// The least and the most.
    Between(usize, usize),
}

impl Size {
    /// That of a definition's message.
    pub fn of(message: &Message<'_>) -> Self {
        let (least, most) = (bytes(message.least), bytes(message.most));
        if least == most {
            Self::Fixed(least)
        } else {
            Self::Between(least, most)
        }
    }
}

/// How a field of variable length moves the ones behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct After {
    /// How many bytes each unit of its count adds.
    pub each: usize,
    /// Whether they are padded to a word.
    pub padded: bool,
}

/// One piece of a message.
#[derive(Debug)]
pub struct Piece {
    /// The field that it is part of, if that has a name. A count is part of what it counts. One of several numbers in a field
    /// is named after its place, such as `point.1`, or in a definition after the member of the structure, such as
    /// `dock.reason`.
    pub field: Option<String>,
    /// Its offset, if the fields of variable length before it are empty.
    pub at: usize,
    /// How each field of variable length before it moves it.
    pub after: Vec<After>,
    /// What it is.
    pub kind: Kind,
}

/// What a piece is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The descriptor of a port with this right.
    Port(String),
    /// The descriptor of out-of-line memory.
    Memory,
    /// A number, by its name in Rust.
    Number(String),
    /// The count of a field, in units of so many bytes, and the most that it can be.
    Count {
        /// How many bytes one unit stands for.
        unit: usize,
        /// The most, which only a field in the body has.
        max: Option<usize>,
    },
    /// The text of a string.
    Text,
    /// Inline bytes.
    Bytes,
    /// The items of an inline list, each of these numbers.
    List(Vec<String>),
}

impl Piece {
    /// Whether the piece holds the byte at `at`, of those after as many fields of variable length.
    pub fn holds(&self, at: usize, after: usize) -> bool {
        let size = match &self.kind {
            Kind::Number(number) => size_of_number(number),
            Kind::Count { .. } => WORD,
            _ => 1,
        };
        self.after.len() == after && (self.at..self.at + size).contains(&at)
    }
}

/// The bytes of a number, without padding. One that Rust does not have is taken for a word, and is a difference anyway.
fn size_of_number(name: &str) -> usize {
    match name {
        "u8" => 1,
        "u16" => 2,
        "u64" | "i64" | "f64" => 8,
        _ => WORD,
    }
}

/// The pieces of a message while they are put together.
struct Pieces {
    pieces: Vec<Piece>,
    at: usize,
    after: Vec<After>,
    /// How many bytes the fields of variable length can add.
    room: usize,
}

impl Pieces {
    fn add(&mut self, field: Option<&str>, kind: Kind, size: usize) {
        self.pieces.push(Piece {
            field: field.map(str::to_owned),
            at: self.at,
            after: self.after.clone(),
            kind,
        });
        self.at += size;
    }

    /// A count and what it counts.
    fn counted(&mut self, field: Option<&str>, unit: usize, max: usize, kind: Kind) {
        let count = Kind::Count {
            unit,
            max: Some(max),
        };
        self.add(field, count, WORD);
        let after = After {
            each: unit,
            padded: !matches!(kind, Kind::List(_)),
        };
        self.add(field, kind, 0);
        self.after.push(after);
        self.room += (unit * max).next_multiple_of(WORD);
    }
}

/// The pieces of a type's layout, and the size of its message.
pub fn of_layout(layout: &[FieldLayout]) -> (Vec<Piece>, Size) {
    fn names(run: &Run) -> impl Iterator<Item = String> + use<> {
        std::iter::repeat_n(run.number.name().to_owned(), run.times)
    }
    /// The definitions' name of a right.
    fn right(disposition: Disposition) -> String {
        match disposition {
            Disposition::MoveReceive => "MOVE_RECEIVE",
            Disposition::MoveSend => "MOVE_SEND",
            Disposition::MoveSendOnce => "MOVE_SEND_ONCE",
            Disposition::CopySend => "COPY_SEND",
            Disposition::MakeSend => "MAKE_SEND",
            Disposition::MakeSendOnce => "MAKE_SEND_ONCE",
        }
        .to_owned()
    }

    let mut message = Pieces {
        pieces: Vec::new(),
        at: HEADER_LEN + WORD,
        after: Vec::new(),
        room: 0,
    };
    for field in layout {
        match field.shape {
            Shape::Port(disposition) => {
                message.add(field.name, Kind::Port(right(disposition)), 12);
            }
            Shape::Memory { .. } => message.add(field.name, Kind::Memory, 16),
            _ => {}
        }
    }
    if message.pieces.is_empty() {
        message.at = HEADER_LEN;
    }
    let descriptors = message.at;
    message.at += NDR;
    for field in layout {
        let name = field.name;
        match field.shape {
            Shape::Port(_) => {}
            Shape::Memory { unit } => message.add(name, Kind::Count { unit, max: None }, WORD),
            Shape::Fixed(runs) => {
                let all = runs.iter().map(|run| run.times).sum();
                let mut index = 0;
                for run in runs {
                    for _ in 0..run.times {
                        let number = run.number;
                        let name = name.map(|name| format!("{name}{}", place(index, all)));
                        let kind = Kind::Number(number.name().to_owned());
                        message.add(name.as_deref(), kind, number.size());
                        index += 1;
                    }
                    message.at = message.at.next_multiple_of(WORD);
                }
            }
            Shape::Text { max } => {
                message.add(name, Kind::Number("u32".to_owned()), WORD);
                message.counted(name, 1, max, Kind::Text);
            }
            Shape::Bytes { max } => message.counted(name, 1, max, Kind::Bytes),
            Shape::List { item, max } => {
                let numbers = item.iter().flat_map(names).collect();
                let size = item
                    .iter()
                    .map(|run| (run.number.size() * run.times).next_multiple_of(WORD))
                    .sum();
                message.counted(name, size, max, Kind::List(numbers));
            }
        }
    }
    // Without a body there is no NDR record.
    let least = if message.at == descriptors + NDR {
        descriptors
    } else {
        message.at
    };
    let size = match message.room {
        0 => Size::Fixed(least),
        room => Size::Between(least, least + room),
    };
    (message.pieces, size)
}

/// The pieces of a definition's layout, at the offsets that it gives.
pub fn of_definition(message: &Message<'_>, layouts: &Layouts<'_>) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for part in &message.parts {
        let after = part.after.iter().map(|varying| After {
            each: bytes(varying.each),
            padded: varying.is_padded,
        });
        let after: Vec<_> = after.collect();
        let mut add = |name: &str, at: u64, kind: Kind| {
            pieces.push(Piece {
                field: Some(name.to_owned()),
                at: bytes(at),
                after: after.clone(),
                kind,
            });
        };
        let field = part.field.and_then(PartField::written);
        let numbers = || {
            let items = part.field.and_then(PartField::items);
            items.map_or_else(Vec::new, |items| numbers(items, &layouts.types))
        };
        match part.role {
            Role::Header | Role::DescriptorCount | Role::Ndr | Role::Padding => {}
            Role::Status => add(&part.name, part.at, Kind::Number("i32".to_owned())),
            Role::Port => {
                let right = match field.and_then(|field| field.ty.as_ref()) {
                    Some(FieldType::Port { right, .. }) => right.word(),
                    _ => "",
                };
                add(&part.name, part.at, Kind::Port(right.to_owned()));
            }
            Role::Memory => add(&part.name, part.at, Kind::Memory),
            Role::Text => add(&part.name, part.at, Kind::Text),
            Role::Bytes => add(&part.name, part.at, Kind::Bytes),
            Role::List => {
                let numbers = numbers().into_iter().map(|number| number.kind).collect();
                add(&part.name, part.at, Kind::List(numbers));
            }
            Role::Number => {
                if let Some((name, kind)) = part
                    .field
                    .and_then(|field| counted(field, message, layouts))
                {
                    add(name, part.at, kind);
                    continue;
                }
                // The word before a string's length is part of the string too.
                let name = match part.field {
                    Some(PartField::TextOffset(string)) => name_of(string),
                    _ => &part.name,
                };
                for number in numbers() {
                    let name = format!("{name}{}", number.name);
                    add(&name, part.at + number.at, Kind::Number(number.kind));
                }
            }
        }
    }
    pieces
}

/// A size or an offset of `skylight-idl`, which has none that is larger than a `u32`.
fn bytes(size: u64) -> usize {
    usize::try_from(size).expect("a size in a message")
}

fn name_of(field: &Field) -> &str {
    field.name.as_ref().map_or("", |name| &name.value)
}

/// The field that `field` counts, and how, if it is a count.
fn counted<'a>(
    field: PartField<'a>,
    message: &Message<'a>,
    layouts: &Layouts<'_>,
) -> Option<(&'a str, Kind)> {
    let (field, of, unit) = match field {
        PartField::TextOffset(_) => return None,
        PartField::TextLength(string) => (string, name_of(string), 1),
        PartField::Written(field) => match &field.ty {
            Some(FieldType::SizeOf(of)) => (field, of.value.as_str(), 1),
            Some(FieldType::CountOf(of)) => {
                let mut fields = message.fields();
                let array = fields.find(|(part, _)| part.name == of.value);
                let items = array.and_then(|(_, array)| array.items());
                let size = items.and_then(|items| layouts.types.item_size(items.ty).ok());
                // There is padding after each item.
                (field, of.value.as_str(), bytes(padded(size.unwrap_or(0))))
            }
            _ => return None,
        },
    };
    let max = field.front.attributes.max();
    let max = max.map(|max| usize::try_from(max.value).expect("a count in a message"));
    Some((of, Kind::Count { unit, max }))
}

/// One number of a field in a definition.
struct Number {
    /// What it is called after the name of the field: `.reason`, `.0`, or nothing if it is all of the field.
    name: String,
    /// Its offset in the field.
    at: u64,
    /// Which number it is.
    kind: String,
}

/// The numbers in the items of a field.
///
/// # Panics
///
/// Panics if a type has no size. The message would have no layout then.
fn numbers(items: Items<'_>, types: &Types<'_>) -> Vec<Number> {
    let size = types.item_size(items.ty).expect("the size of a type");
    match types.members(items.ty).expect("the members of a type") {
        Members::Numbers(number, count) => {
            let all = bytes(count * items.times);
            let numbers = (0..all).zip(0..).map(|(index, before)| Number {
                name: place(index, all),
                at: before * number_size(number),
                kind: number.word().to_owned(),
            });
            numbers.collect()
        }
        Members::Fields(fields) => {
            let mut result = Vec::new();
            for index in 0..items.times {
                let of = place(bytes(index), bytes(items.times));
                for member in &fields {
                    let inner = numbers(member.items, types).into_iter();
                    result.extend(inner.map(|number| Number {
                        name: format!("{of}.{}{}", name_of(member.field), number.name),
                        at: index * size + member.at + number.at,
                        ..number
                    }));
                }
            }
            result
        }
    }
}

/// What the number at `index` of so many is called after the name of their field.
fn place(index: usize, times: usize) -> String {
    match times {
        1 => String::new(),
        _ => format!(".{index}"),
    }
}
