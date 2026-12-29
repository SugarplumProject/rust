//! The documentation of the types.

use skylight_idl::definitions::Way;
use skylight_idl::words::{NameSource, TypeKind};

use super::{Section, field_names};
use crate::context::Context;
use crate::describe::names_of_type;
use crate::links::BOOK;
use crate::model::{Field, Meaning, Number, Type, Wired};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::text::{Paragraph, Text, known, listing, said, uncapitalized};
use crate::wire::{shown, wire_in_words};
use skylight_idl::value::Value;

pub(super) fn section(
    context: &Context<'_>,
    name: &str,
    home: &str,
    has_constants: bool,
) -> Result<Section, Problem> {
    /// How a thing with this id comes and goes.
    fn lifetime(
        context: &Context<'_>,
        definition: &Type<'_>,
        home: &str,
    ) -> Result<Vec<Paragraph>, Problem> {
        let Some(life) = &definition.life else {
            return Ok(Vec::new());
        };
        let mut items: Vec<Text> = Vec::new();
        for (label, text) in [
            ("Made by", &life.made_by),
            ("Ends with", &life.ends_with),
            ("After that", &life.after_end),
        ] {
            if let Some(text) = text {
                let text = context.text(text, home, &FieldNames::default())?;
                items.push(said!("- **", label, ":** ", text));
            }
        }
        if let Some(last) = items.pop() {
            items.push(known(last, &life.evidence));
        }
        Ok(vec![Paragraph::title("Lifetime"), Paragraph::Lines(items)])
    }

    /// The routines with a message that has the type, or a structure with it.
    fn users(context: &Context<'_>, name: &str, home: &str) -> Result<Vec<Paragraph>, Problem> {
        fn has(context: &Context<'_>, field: &Field<'_>, name: &str) -> bool {
            let mut named = field.ty.iter().flat_map(names_of_type);
            named.any(|kind| {
                let mut fields = context.fields_of(kind).iter();
                kind == name || fields.any(|field| has(context, field, name))
            })
        }

        let mut users = Vec::new();
        for (routine, definition) in &context.model.routines {
            let mut fields = Way::ALL.into_iter().flat_map(|way| definition.fields(way));
            if !fields.any(|field| has(context, field, name)) {
                continue;
            }
            let link = context.link(routine, home)?;
            // A list of links to the book is hard to read.
            users.push(if link.contains(BOOK) {
                format!("`{routine}`")
            } else {
                link
            });
        }
        if users.is_empty() {
            return Ok(Vec::new());
        }
        let users = listing(&users, "and");
        Ok(vec![
            Paragraph::title("Used by"),
            Paragraph::one(format!("{users}.")),
        ])
    }

    let Some(definition) = context.definition(name) else {
        return Err(Problem::new(format!("the definitions have no type {name}")));
    };
    let names = field_names(context, name, &definition.fields);
    let mut bullets = Vec::new();
    if let Some(apple) = &definition.apple {
        let said = said!("- **Apple's name:** `", &apple.name, "`");
        let source = apple.source;
        let said = match source.value {
            NameSource::Community => said!(said, " in a header from the community, "),
            NameSource::Header => said!(said, " *(public)*, in "),
            NameSource::Binary => said!(said, " *(binary)*, in "),
        };
        let found_in = apple
            .found_in
            .clone()
            .reworded(|place| place.strip_prefix("in ").unwrap_or(place).to_owned());
        bullets.push(said!(said.showing(source.place), found_in, "."));
    }
    let wire = match &definition.wired {
        Wired::Struct(size) => format!("{size} bytes"),
        // The fields are of the parameter's type, and nothing here could say how large they are.
        Wired::Varies if definition.kind == TypeKind::Struct => {
            let message = format!("{name}: a structure with a parameter can only be in the book");
            return Err(Problem::new(message));
        }
        Wired::Varies => "the number that is with it in each field".to_owned(),
        Wired::Other { words, .. } if definition.kind == TypeKind::Blob => {
            format!("bytes (`{words}`)")
        }
        Wired::Other { wire, .. } => wire_in_words(wire, None, false),
    };
    bullets.push(format!("- **On the wire:** {wire}.").into());
    let summary = context.text(&definition.summary, home, &names)?;
    let summary = known(summary, &definition.evidence);

    let mut rest = fields(context, definition, home, &names)?;
    rest.extend(values(context, definition, has_constants, home)?);
    rest.extend(lifetime(context, definition, home)?);
    rest.extend(context.ending(&definition.notes, home, &names)?);
    rest.extend(users(context, name, home)?);
    Ok(Section {
        intro: vec![Paragraph::one(summary), Paragraph::Lines(bullets)],
        rest,
    })
}

/// The fields of a structure, each at its offset in it.
fn fields(
    context: &Context<'_>,
    definition: &Type<'_>,
    home: &str,
    names: &FieldNames,
) -> Result<Vec<Paragraph>, Problem> {
    let fields = &definition.fields;
    if fields.is_empty() {
        return Ok(Vec::new());
    }
    let items = fields.iter().map(|field| {
        if field.name.is_empty() {
            let message = "a field needs a name for the documentation of its structure";
            return Err(context.model.places.problem(field.evidence.place, message));
        }
        let name = names.of(&field.name);
        let item = context.item(&name, field, fields, home, names)?;
        Ok(item.as_item())
    });
    let items = items.collect::<Result<_, _>>()?;
    Ok(vec![Paragraph::title("Fields"), Paragraph::Lines(items)])
}

/// What each value or bit means.
fn values(
    context: &Context<'_>,
    definition: &Type<'_>,
    has_constants: bool,
    home: &str,
) -> Result<Vec<Paragraph>, Problem> {
    let none = FieldNames::default();
    let mut items = Vec::new();
    let values = definition.values.iter();
    let values = values.filter(|value| !has_constants || value.name.is_none());
    for value in values {
        let number = match value.number {
            Number::Bit(bit) => format!("Bit {bit}"),
            Number::Integer(number) => {
                format!("`{}`", shown(&Value::Integer(number), definition.is_hex))
            }
            Number::Text(text) => format!("`{text}`"),
        };
        let mut item = Text::from(format!("- {number}"));
        if let Some(name) = value.name {
            item += format!(", `{name}`");
        }
        if let Some(apple) = &value.apple {
            item = said!(item, " (`", apple, "`)");
        }
        let text = match &value.meaning {
            Meaning::Known(text) | Meaning::Ignored(text) => context.text(text, home, &none)?,
            Meaning::Unknown(text) => context.not_understood(text, home, &none)?,
            Meaning::Untold => {
                let message = "this value has no text, so nobody knows what it means";
                return Err(context.model.places.problem(value.evidence.place, message));
            }
        };
        items.push(said!(
            item,
            ": ",
            uncapitalized(known(text, &value.evidence))
        ));
    }
    if let Some((text, evidence)) = &definition.others {
        let text = known(context.text(text, home, &none)?, evidence);
        items.push(said!("- Any other: ", uncapitalized(text)));
    }
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let is_flags = definition.kind == TypeKind::Flags;
    let has_others = has_constants && definition.values.iter().any(|value| value.name.is_some());
    let title = match (is_flags, has_others) {
        (true, false) => "Bits",
        (true, true) => "Other bits",
        (false, false) => "Values",
        (false, true) => "Other values",
    };
    Ok(vec![Paragraph::title(title), Paragraph::Lines(items)])
}
