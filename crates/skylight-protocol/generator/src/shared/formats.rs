//! The documentation of the formats.

use std::collections::BTreeMap;

use skylight_idl::ast::Senders;

use super::{Section, field_names};
use crate::context::Context;
use crate::events::{self, EVENT, FIELD_ID};
use crate::model::{Field, Format, PanelField, PanelPlace};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::text::{Paragraph, Text, capitalized, known, said, uncapitalized};
use crate::wire::{code, in_words, none_of, on_wire, place};

pub(super) fn section(context: &Context<'_>, name: &str, home: &str) -> Result<Section, Problem> {
    /// The recorded bytes of a format, and the values in them.
    fn examples(
        context: &Context<'_>,
        format: &Format<'_>,
        home: &str,
        names: &FieldNames,
    ) -> Result<Vec<Paragraph>, Problem> {
        let title = match format.examples.len() {
            0 => return Ok(Vec::new()),
            1 => "Example",
            _ => "Examples",
        };
        let fields = format.panels.iter().flat_map(|panel| &panel.fields);
        let fields: BTreeMap<&str, &Field<'_>> = fields
            .map(|field| (field.field.name.as_str(), &field.field))
            .collect();
        let mut section = vec![Paragraph::title(title)];
        for example in &format.examples {
            let mut values = Vec::new();
            let mut of_event = BTreeMap::new();
            for (name, value) in &example.values {
                // The format word is the first of an event, and `kind` that of a record of the stream.
                match name.as_str() {
                    "format" => of_event = events::by_name(context)?,
                    "kind" => of_event.clear(),
                    _ => {}
                }
                let (field, ours) = match of_event.get(name.as_str()) {
                    Some((field, ours)) => (Some(*field), (*ours).to_owned()),
                    None => (fields.get(name.as_str()).copied(), names.of(name)),
                };
                if let Some(value) = value {
                    values.push(format!("`{ours}` = {}", code(field, value)?));
                }
            }
            let about = context.example_of(&example.example, home, &FieldNames::default())?;
            section.push(Paragraph::one(about + "."));
            let bytes = Text::from(format!("- Bytes: `{}`.", in_words(example.bytes.value)));
            section.push(Paragraph::Lines(vec![
                bytes.showing(example.bytes.place),
                format!("- Values: {}.", values.join(", ")).into(),
            ]));
        }
        Ok(section)
    }

    let format = context.format(name)?;
    let fields = format.panels.iter().flat_map(|panel| &panel.fields);
    let names = field_names(context, name, fields.map(|field| &field.field));
    let Some(summary) = &format.summary else {
        let message = format!("{name}: a format without a text can only be in the book");
        return Err(Problem::new(message));
    };
    let mut summary = context.text(summary, home, &names)?;
    if let Some(evidence) = &format.summary_evidence {
        summary = known(summary, evidence);
    }
    let senders = match format.sent_by {
        Senders::Server => "WindowServer",
        Senders::Client => "the client",
        Senders::Both => "both sides",
    };
    let senders = format!("- **Sent by:** {senders}.");

    let none = FieldNames::default();
    let mut rest = Vec::new();
    for panel in &format.panels {
        let title = context.text(&panel.title, home, &none)?;
        rest.push(Paragraph::one(said!("# ", title)));
        if let Some(summary) = &panel.summary {
            rest.push(Paragraph::one(context.text(summary, home, &none)?));
        }
        let mut items = Vec::new();
        for field in &panel.fields {
            items.extend(panel_field(context, name, field, home, &names)?);
        }
        rest.push(Paragraph::Lines(items));
    }
    rest.extend(examples(context, format, home, &names)?);
    rest.extend(context.ending(&format.notes, home, &names)?);
    Ok(Section {
        intro: vec![Paragraph::one(summary), Paragraph::one(senders)],
        rest,
    })
}

/// The item of a list about a field of a format, and one for each of its values.
fn panel_field(
    context: &Context<'_>,
    format: &str,
    panel_field: &PanelField<'_>,
    home: &str,
    names: &FieldNames,
) -> Result<Vec<Text>, Problem> {
    let PanelField {
        field,
        place: at,
        repeats,
        // Only a field of an event says these, and `events` writes about those.
        events: _,
        seen,
        values,
    } = panel_field;
    let none = FieldNames::default();
    let link = match at {
        PanelPlace::Key(key) => events::link(context, *key, home),
        PanelPlace::Offset(_) | PanelPlace::Bits { .. } => None,
    };
    if let PanelPlace::Key(key) = at
        && format == EVENT
        && events::name(context, *key).is_some()
    {
        // The constant has all that is known.
        let link = link.ok_or_else(|| {
            Problem::new(format!(
                "{format}: the crate {home} can't name `{FIELD_ID}`"
            ))
        })?;
        return Ok(vec![format!("- {link}: field {key}.").into()]);
    }
    let mut place_there = match at {
        PanelPlace::Bits { first, last } => format!("bits {first} to {last}"),
        PanelPlace::Key(key) => match link {
            Some(link) => format!("field {key} ({link})"),
            None => format!("field {key}"),
        },
        PanelPlace::Offset(None) => "after the field before it".to_owned(),
        PanelPlace::Offset(Some(_)) => place(&field.at),
    };
    let mut layout = Text::default();
    if let Some(title) = repeats {
        layout = said!(", repeated: see “", title, "”");
    } else if !matches!(at, PanelPlace::Bits { .. }) {
        place_there += ", ";
        place_there += &if field.kind == "bytes" {
            "bytes".to_owned()
        } else {
            on_wire(field)?
        };
        if field.is_big_endian {
            place_there += " (big-endian)";
        }
        if let Some(link) = context.link_of_type(field, home, |_| true)? {
            place_there += &format!(" ({link})");
        }
    }
    let meaning = context.meaning_alone(field, home, names)?;
    let meaning = uncapitalized(known(meaning, &field.evidence));
    let mut said = vec![meaning, said!(capitalized(&place_there), layout, ".")];
    let means_none = none_of(field)?;
    if !means_none.is_empty() {
        said.push(means_none);
    }
    if let Some(seen) = seen {
        said.push(said!("Seen: ", context.text(seen, home, names)?, "."));
    }
    if let Some(note) = &field.note {
        said.push(context.text(note, home, names)?);
    }
    let start = format!("- `{}`: ", names.of(&field.name));
    let mut items = vec![said!(start, Text::joined(said, " "))];
    for value in values {
        let text = known(context.text(&value.meaning, home, &none)?, &value.evidence);
        items.push(said!(format!("  - {}: ", value.number), text));
    }
    Ok(items)
}
