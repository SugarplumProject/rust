//! The constants of `FieldId` and `EventType`, which have what is known about each field and each type of an event.

use std::collections::BTreeMap;

use skylight_idl::layout::OnWire;
use skylight_idl::words::NumberType;

use crate::HEADER;
use crate::context::Context;
use crate::model::{Field, Meaning, Number, PanelField, PanelPlace, Type, Wire, Wired};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::text::{Paragraph, Text, as_comment, known, number_word, said};

/// The format with the fields of an event.
pub(crate) const EVENT: &str = "Event";
/// The type with the numbers of the events.
pub(crate) const EVENT_TYPE: &str = "EventType";
/// Our type for the number of a field.
pub(crate) const FIELD_ID: &str = "FieldId";
/// The crates whose files have the constants.
const FIELDS_HOME: &str = "connection";
const TYPES_HOME: &str = "models";

/// A field of an event.
struct EventField<'c> {
    key: i128,
    field: &'c PanelField<'c>,
    /// Its constant.
    name: &'c str,
    /// The title of the layout that it is in.
    group: &'c str,
}

/// The constant of a field.
pub(crate) fn name<'c>(context: &Context<'c>, key: i128) -> Option<&'c str> {
    let names = &context.settings.events.as_ref()?.names;
    names.words(&key.to_string())
}

/// A link to the constant of a field, if it has one that the crate `home` can name.
pub(crate) fn link(context: &Context<'_>, key: i128, home: &str) -> Option<String> {
    context.use_type(FIELD_ID);
    let constant = format!("{FIELD_ID}::{}", name(context, key)?);
    let module = context.module(FIELD_ID).unwrap_or_default();
    context.reached(&constant, &format!("{module}::{constant}"), home)
}

/// The fields of an event by their names in the definitions, each with its constant.
pub(crate) fn by_name<'c>(
    context: &Context<'c>,
) -> Result<BTreeMap<&'c str, (&'c Field<'c>, &'c str)>, Problem> {
    let constants = context.settings.events.as_ref().map(|events| &events.names);
    let panels = &context.format(EVENT)?.panels;
    let fields = panels.iter().flat_map(|panel| &panel.fields);
    let named = fields.map(|PanelField { field, place, .. }| {
        let constant = match place {
            PanelPlace::Key(key) => constants.and_then(|names| names.peek(&key.to_string())),
            PanelPlace::Offset(_) | PanelPlace::Bits { .. } => None,
        };
        (&*field.name, (field, constant.unwrap_or(&field.name)))
    });
    Ok(named.collect())
}

/// The fields in the order of their numbers.
fn event_fields<'c>(context: &Context<'c>) -> Result<Vec<EventField<'c>>, Problem> {
    let mut fields = Vec::new();
    for panel in &context.format(EVENT)?.panels {
        for field in &panel.fields {
            if let PanelPlace::Key(key) = field.place {
                fields.push((key, field, panel.title.as_str()));
            }
        }
    }
    fields.sort_by_key(|(key, ..)| *key);
    let named = fields.into_iter().map(|(key, field, group)| {
        let name = name(context, key);
        let missing = || Problem::new(format!("events.names: field {key} has no name"));
        let name = name.ok_or_else(missing)?;
        Ok(EventField {
            key,
            field,
            name,
            group,
        })
    });
    named.collect()
}

/// The paragraphs about a field.
fn field_docs(context: &Context<'_>, event: &EventField<'_>) -> Result<Vec<Paragraph>, Problem> {
    /// The events that have a field, as it goes on after "in".
    fn events_with(context: &Context<'_>, field: &EventField<'_>) -> Result<Text, Problem> {
        let EventField { key, group, .. } = field;
        let Some(events) = &field.field.events else {
            let groups = context
                .settings
                .events
                .as_ref()
                .map(|events| &events.groups);
            let events = groups.and_then(|groups| groups.words(group));
            let missing = || {
                let message = format!(
                    "events.groups: field {key} doesn't say which events have it, and neither does '{group}'"
                );
                Problem::new(message)
            };
            return Ok(events.ok_or_else(missing)?.into());
        };
        Ok(events.clone().reworded(|events| {
            if events == "all" {
                "every event".to_owned()
            } else if events.contains("events") {
                events.to_owned()
            } else if events.starts_with("types ") {
                format!("events of {events}")
            } else {
                format!("{} events", events.replace(", ", " and "))
            }
        }))
    }

    let none = FieldNames::default();
    let EventField { key, .. } = event;
    let PanelField {
        field,
        place: _,
        // The type of an event's field is no other layout.
        repeats: _,
        // `events_with` has them.
        events: _,
        seen,
        values,
    } = event.field;
    let meaning = context.meaning_alone(field, FIELDS_HOME, &none)?;
    let mut text = known(meaning, &field.evidence);
    let docs = context.settings.events.as_ref().map(|events| &events.docs);
    if let Some(doc) = docs.and_then(|docs| docs.words(&key.to_string())) {
        text = said!(text, " ", doc);
    }
    let what = if field.kind == "bytes" {
        "bytes".to_owned()
    } else {
        let is_defined = context.definition(field.kind).is_some();
        let kind = if is_defined {
            context.link(field.kind, FIELDS_HOME)?
        } else {
            format!("`{}`", field.kind)
        };
        let what = if field.is_list {
            format!("a list of {kind}")
        } else {
            format!("{} {kind}", number_word(field.times.unwrap_or(1)))
        };
        match &field.wire {
            _ if !is_defined => what,
            Wire::Numbers(numbers) => format!("{what} (`{numbers}`)"),
            _ => {
                let message = format!("field {key} of an event is of a type with no fixed size");
                return Err(Problem::new(message));
            }
        }
    };
    let place = said!(
        format!("Field {key}, {what}, in "),
        events_with(context, event)?,
        "."
    );
    let mut paragraphs = Vec::new();
    let mut rest = Vec::new();
    if values.is_empty() {
        paragraphs.push(Paragraph::one(text));
        rest.push(place);
    } else {
        paragraphs.push(Paragraph::one(said!(text, " ", place)));
        let items = values.iter().map(|value| {
            let text = context.text(&value.meaning, FIELDS_HOME, &none)?;
            let text = known(text, &value.evidence);
            Ok(said!(format!("- {}: ", value.number), text))
        });
        paragraphs.push(Paragraph::Lines(items.collect::<Result<_, _>>()?));
    }
    if let Some(seen) = seen {
        let seen = context.text(seen, FIELDS_HOME, &none)?;
        rest.push(said!("Seen: ", seen, "."));
    }
    if let Some(note) = &field.note {
        rest.push(context.text(note, FIELDS_HOME, &none)?);
    }
    if !rest.is_empty() {
        paragraphs.push(Paragraph::one(Text::joined(rest, " ")));
    }
    Ok(paragraphs)
}

/// A file with an `impl` that has these constants. The type is public there because rustdoc shows the source of a file only if it
/// has an item of its own, which an `impl` is not.
fn constants(kind: &str, lines: Vec<Text>) -> Text {
    let start = format!("{HEADER}\n\npub use super::{kind};\n\nimpl {kind} {{\n");
    said!(start, Text::joined(lines, "\n"), "\n}\n")
}

/// The constants of `FieldId`.
pub(crate) fn field_constants(context: &Context<'_>) -> Result<Text, Problem> {
    let mut lines = Vec::new();
    for event in event_fields(context)? {
        lines.push(as_comment(&field_docs(context, &event)?, 4));
        let EventField { key, name, .. } = event;
        lines.push(format!("    pub const {name}: Self = Self({key});").into());
    }
    Ok(constants(FIELD_ID, lines))
}

/// What each field is on the wire, for the tests.
pub(crate) fn field_shapes(context: &Context<'_>) -> Result<Text, Problem> {
    let mut rows = String::new();
    for EventField {
        key, field, name, ..
    } in event_fields(context)?
    {
        let field = &field.field;
        let wire = match &field.wire {
            Wire::Numbers(OnWire::One(NumberType::U32 | NumberType::I32)) => Some("Int"),
            Wire::Numbers(OnWire::One(NumberType::U64)) => Some("Wide"),
            Wire::Numbers(OnWire::One(NumberType::F32)) => Some("Float"),
            _ if field.kind == "bytes" => Some("Bytes"),
            _ => None,
        };
        // The recorded ones are big-endian if they have a point, and no others are.
        let wire = wire.filter(|wire| (*wire == "Float") == field.is_big_endian);
        let wire = wire.ok_or_else(|| {
            let message = format!("field {key} of an event is of a type that no recorded one has");
            Problem::new(message)
        })?;
        let count = if field.is_list || field.kind == "bytes" {
            "None".to_owned()
        } else {
            format!("Some({})", field.times.unwrap_or(1))
        };
        rows += &format!("    (FieldId::{name}, Wire::{wire}, {count}),\n");
    }
    Ok(format!(
        "{HEADER}

use super::{{FieldId, Wire}};

/// Each field, the type of its values, and how many there are, unless that varies.
pub(super) const SHAPES: &[(FieldId, Wire, Option<usize>)] = &[
{rows}];
"
    )
    .into())
}

/// The constants of `EventType`.
pub(crate) fn type_constants(context: &Context<'_>) -> Result<Text, Problem> {
    /// Where the first sentence ends, which says what the type is.
    fn first_sentence(text: &str) -> Option<usize> {
        let ends = text.match_indices('.').map(|(at, _)| at);
        let is_in_word = |next: char| next.is_alphanumeric() || next == '_';
        ends.into_iter()
            .find(|at| !text[at + 1..].starts_with(is_in_word))
    }

    let problem = |message: String| Problem::new(format!("types.{EVENT_TYPE}: {message}"));
    let Some(Type {
        values,
        wired: Wired::Other { .. },
        ..
    }) = context.definition(EVENT_TYPE)
    else {
        return Err(problem("the definitions have no such enum".to_owned()));
    };
    let mut lines = Vec::new();
    for value in values {
        let number = match value.number {
            Number::Integer(number) => number,
            Number::Text(_) | Number::Bit(_) => {
                return Err(problem("a value is no number".to_owned()));
            }
        };
        let name = value.name;
        let name = name.ok_or_else(|| problem(format!("{number} has no name")))?;
        let Meaning::Known(meaning) = &value.meaning else {
            return Err(problem(format!("nobody knows what {number} means")));
        };
        let mut text = context.text(meaning, TYPES_HOME, &FieldNames::default())?;
        if let Some(apple) = &value.apple {
            let end = first_sentence(text.as_str());
            let no_sentence = || problem(format!("the meaning of {number} is no sentence"));
            let end = end.ok_or_else(no_sentence)?;
            let with_apple = |text: &str| {
                let (start, rest) = text.split_at(end);
                format!("{start} (`{}`){rest}", apple.as_str())
            };
            text = text.reworded(with_apple).showing_all(apple);
        }
        let docs = Paragraph::one(known(text, &value.evidence));
        lines.push(as_comment(&[docs], 4));
        lines.push(format!("    pub const {name}: Self = Self({number});").into());
    }
    Ok(constants(EVENT_TYPE, lines))
}
