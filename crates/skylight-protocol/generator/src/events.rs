//! The constants of `FieldId`, which have what is known about each field of an event.

use std::collections::{BTreeMap, BTreeSet};

use skylight_idl::layout::OnWire;
use skylight_idl::rust_names;
use skylight_idl::words::NumberType;

use crate::context::Context;
use crate::model::{Field, PanelField, PanelPlace, Wire};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::roots::Part;
use crate::text::{Paragraph, Text, as_comment, known, number_word, said};
use crate::wire::none_of;

/// The format with the fields of an event.
pub(crate) const EVENT: &str = "Event";
/// Our type for the number of a field.
pub(crate) const FIELD_ID: &str = "FieldId";
/// The crate and the module with the constants.
pub(crate) const HOME: &str = "connection";
pub(crate) const MODULE: &str = "event_stream";

/// A field of an event.
struct EventField<'c> {
    key: i128,
    field: &'c PanelField<'c>,
    /// Its constant.
    name: String,
    /// Which events have it, if it or its layout says so.
    events: Option<&'c Text>,
}

/// The constant of a field: its name in capitals, or its number if it has none.
fn name(field: &PanelField<'_>, key: i128) -> String {
    let name = &field.field.name;
    if name.is_empty() || rust_names::is_nameless(name) {
        format!("UNKNOWN_{key}")
    } else {
        name.to_uppercase()
    }
}

/// A link to the constant of a field, if the crate `home` can name it.
pub(crate) fn link(
    context: &Context<'_>,
    field: &PanelField<'_>,
    key: i128,
    home: &str,
) -> Option<String> {
    context.use_type(FIELD_ID);
    let constant = format!("{FIELD_ID}::{}", name(field, key));
    let module = context.module(FIELD_ID).unwrap_or_default();
    context.reached(&constant, &format!("{module}::{constant}"), home)
}

/// The fields of an event by their names in the definitions, each with its constant.
pub(crate) fn by_name<'c>(
    context: &Context<'c>,
) -> Result<BTreeMap<&'c str, (&'c Field<'c>, String)>, Problem> {
    let panels = &context.format(EVENT)?.panels;
    let fields = panels.iter().flat_map(|panel| &panel.fields);
    let named = fields.map(|field| {
        let constant = match field.place {
            PanelPlace::Key(key) => name(field, key),
            PanelPlace::Offset(_) | PanelPlace::Bits { .. } => field.field.name.clone(),
        };
        (&*field.field.name, (&field.field, constant))
    });
    Ok(named.collect())
}

/// The fields in the order of their numbers.
fn event_fields<'c>(context: &Context<'c>) -> Result<Vec<EventField<'c>>, Problem> {
    let mut fields = Vec::new();
    for panel in &context.format(EVENT)?.panels {
        for field in &panel.fields {
            if let PanelPlace::Key(key) = field.place {
                fields.push((key, field, field.events.as_ref().or(panel.events.as_ref())));
            }
        }
    }
    fields.sort_by_key(|(key, ..)| *key);
    let named = fields.into_iter().map(|(key, field, events)| EventField {
        key,
        field,
        name: name(field, key),
        events,
    });
    Ok(named.collect())
}

/// The paragraphs about a field.
fn field_docs(context: &Context<'_>, event: &EventField<'_>) -> Result<Vec<Paragraph>, Problem> {
    /// The events that have a field, as it goes on after "in".
    fn events_with(field: &EventField<'_>) -> Result<Text, Problem> {
        let events = field.events.ok_or_else(|| {
            let message = format!(
                "field {} of an event doesn't say which events have it, and neither does its layout",
                field.key
            );
            Problem::new(message)
        })?;
        Ok(events.clone().reworded(|events| {
            if events == "all" {
                "every event".to_owned()
            } else if events.contains("event") {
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
    let meaning = context.meaning_alone(field, HOME, &none)?;
    let mut text = known(meaning, &field.evidence);
    let docs = context.settings.events.as_ref().map(|events| &events.docs);
    if let Some(doc) = docs.and_then(|docs| docs.words(&key.to_string())) {
        text = said!(text, " ", doc);
    }
    let what = if field.kind == "bytes" {
        "bytes".to_owned()
    } else {
        let link = context.link_of_type(field, HOME, |_| true)?;
        let is_defined = link.is_some();
        let kind = link.unwrap_or_else(|| format!("`{}`", field.type_in_words()));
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
        events_with(event)?,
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
            let text = context.text(&value.meaning, HOME, &none)?;
            let text = known(text, &value.evidence);
            Ok(said!(format!("- {}: ", value.number), text))
        });
        paragraphs.push(Paragraph::Lines(items.collect::<Result<_, _>>()?));
    }
    if let Some(seen) = seen {
        let seen = context.text(seen, HOME, &none)?;
        rest.push(said!("Seen: ", seen, "."));
    }
    let means_none = none_of(field)?;
    if !means_none.is_empty() {
        rest.push(means_none);
    }
    if let Some(note) = &field.note {
        rest.push(context.text(note, HOME, &none)?);
    }
    if !rest.is_empty() {
        paragraphs.push(Paragraph::one(Text::joined(rest, " ")));
    }
    Ok(paragraphs)
}

/// The constants of `FieldId`.
pub(crate) fn field_constants(context: &Context<'_>) -> Result<Part, Problem> {
    let mut lines = Vec::new();
    for event in event_fields(context)? {
        lines.push(as_comment(&field_docs(context, &event)?, 4));
        let EventField { key, name, .. } = event;
        lines.push(format!("    pub const {name}: Self = Self({key});").into());
    }
    Ok(Part {
        text: said!(
            format!("impl {FIELD_ID} {{\n"),
            Text::joined(lines, "\n"),
            "\n}"
        ),
        imports: BTreeSet::from([format!("crate::{MODULE}::{FIELD_ID}")]),
        declares: None,
    })
}

/// What each field is on the wire, for the tests.
pub(crate) fn field_shapes(context: &Context<'_>) -> Result<Part, Problem> {
    let mut rows = String::new();
    for EventField {
        key, field, name, ..
    } in event_fields(context)?
    {
        let field = &field.field;
        let (number, times) = match field.wire {
            Wire::Numbers(OnWire::One(number)) => (Some(number), 1),
            Wire::Numbers(OnWire::Several(number, times)) => (Some(number), times),
            _ => (None, 1),
        };
        let wire = match number {
            Some(NumberType::U32 | NumberType::I32) => Some("Int"),
            Some(NumberType::U64) => Some("Wide"),
            Some(NumberType::F32) => Some("Float"),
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
            format!("Some({})", times.saturating_mul(field.times.unwrap_or(1)))
        };
        rows += &format!("    (FieldId::{name}, Wire::{wire}, {count}),\n");
    }
    let start = "/// Each field, the type of its values, and how many there are, unless that varies.\npub(crate) const SHAPES: &[(FieldId, Wire, Option<usize>)] = &[\n";
    Ok(Part {
        text: format!("{start}{rows}];").into(),
        imports: BTreeSet::from([
            format!("crate::{MODULE}::{FIELD_ID}"),
            format!("crate::{MODULE}::shapes::Wire"),
        ]),
        declares: None,
    })
}
