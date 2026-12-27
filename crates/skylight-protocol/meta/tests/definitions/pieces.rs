//! A message as a list of pieces, made both from a type's layout and from its definition so that the two can be compared: a
//! piece is one number, one count, one descriptor or one field of variable length. A type can have one field where the
//! definition has two, such as a point for `x` and `y`, and none for the size of a string or of memory. Their pieces are the
//! same.
//!
//! The numbers and the rights of ports are strings here, not a `Number` and a `Disposition`: a name in the definitions that
//! Rust has none for is then reported as a difference, with all others, and does not end the test.

use std::collections::BTreeMap;

use sugarplum_skylight_protocol::layout::{FieldLayout, Run, Shape};
use sugarplum_skylight_protocol::message::{Disposition, HEADER_LEN};

use crate::export::{After, Export, Field, Message, Place, Size, Type};

/// The bytes of a word, to which each field of a body is padded.
const WORD: usize = 4;
/// The bytes of the NDR record in front of the body.
const NDR: usize = 8;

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

/// The pieces of a definition, at the offsets that it gives. A `reply` without descriptors has a status, which the definitions
/// don't list.
pub fn of_definition(message: &Message, export: &Export, reply: bool) -> Vec<Piece> {
    let mut pieces = Vec::new();
    if reply && message.fields.iter().all(|field| field.place.is_none()) {
        pieces.push(Piece {
            field: Some("status".to_owned()),
            at: HEADER_LEN + NDR,
            after: Vec::new(),
            kind: Kind::Number("i32".to_owned()),
        });
    }
    for (index, field) in message.fields.iter().enumerate() {
        let mut add = |name: &str, at: usize, kind: Kind| {
            pieces.push(Piece {
                field: Some(name.to_owned()),
                at,
                after: field.after.clone(),
                kind,
            });
        };
        // The word before a string's length is part of the string too.
        let string = message.fields.get(index + 1).and_then(|next| {
            let of = next.length_of.as_ref()?;
            (field.name == format!("{of}_offset")).then_some(of)
        });
        let numbers = || numbers(&field.kind, field.times, &export.types);
        match (field.place, field.wire.as_deref()) {
            (Some(Place::Port), _) => {
                let right = field.right.clone().unwrap_or_default();
                add(&field.name, field.at, Kind::Port(right));
            }
            (Some(Place::Memory), _) => add(&field.name, field.at, Kind::Memory),
            (None, Some("text")) => add(&field.name, field.at, Kind::Text),
            (None, Some("bytes")) => add(&field.name, field.at, Kind::Bytes),
            (None, _) if field.list => {
                let numbers = numbers().into_iter().map(|part| part.number).collect();
                add(&field.name, field.at, Kind::List(numbers));
            }
            (None, _) => match counted(field, message, export) {
                Some((name, kind)) => add(name, field.at, kind),
                None => {
                    for part in numbers() {
                        let name = format!("{}{}", string.unwrap_or(&field.name), part.name);
                        add(&name, field.at + part.at, Kind::Number(part.number));
                    }
                }
            },
        }
    }
    pieces
}

/// The field that `field` counts, and how, if it is a count.
fn counted<'a>(field: &'a Field, message: &Message, export: &Export) -> Option<(&'a str, Kind)> {
    let max = field.max;
    if let Some(of) = field.size_of.as_ref().or(field.length_of.as_ref()) {
        return Some((of, Kind::Count { unit: 1, max }));
    }
    let of = field.count_of.as_ref()?;
    let array = message.fields.iter().find(|other| other.name == *of);
    let kind = array.map_or("", |array| &array.kind);
    let unit = size_of_type(kind, 1, &export.types);
    Some((of, Kind::Count { unit, max }))
}

/// The bytes of so many values of a type, with the padding after each.
fn size_of_type(kind: &str, times: usize, types: &BTreeMap<String, Type>) -> usize {
    numbers(kind, times, types)
        .last()
        .map_or(0, |part| part.at + size_of_number(&part.number))
        .next_multiple_of(WORD)
}

/// One number of a field in a definition.
struct Part {
    /// What it is called after the name of the field: `.reason`, `.0`, or nothing if it is all of the field.
    name: String,
    /// Its offset in the field.
    at: usize,
    /// Which number it is.
    number: String,
}

/// The numbers in so many values of a type.
fn numbers(kind: &str, times: usize, types: &BTreeMap<String, Type>) -> Vec<Part> {
    let row = |number: &str, times: usize| {
        (0..times)
            .map(|index| Part {
                name: place(index, times),
                at: index * size_of_number(number),
                number: number.to_owned(),
            })
            .collect()
    };
    let Some(known) = types.get(kind) else {
        return row(kind, times);
    };
    let Some(wire) = &known.wire else {
        let mut result = Vec::new();
        let mut at = 0;
        for index in 0..times {
            let of = place(index, times);
            for member in &known.fields {
                let inner = numbers(&member.kind, member.times, types);
                result.extend(inner.into_iter().map(|part| Part {
                    name: format!("{of}.{}{}", member.name, part.name),
                    at: at + part.at,
                    ..part
                }));
                at += size_of_type(&member.kind, member.times, types);
            }
        }
        return result;
    };
    match wire.strip_suffix(']').and_then(|wire| wire.split_once('[')) {
        Some((number, count)) => {
            let count: usize = count
                .parse()
                .unwrap_or_else(|_| panic!("no array {wire:?}"));
            row(number, count * times)
        }
        None => row(wire, times),
    }
}

/// What the number at `index` of so many is called after the name of their field.
fn place(index: usize, times: usize) -> String {
    match times {
        1 => String::new(),
        _ => format!(".{index}"),
    }
}
