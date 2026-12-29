//! What a field means and where it is, for the messages, the types and the formats.

use crate::context::{Context, names_in};
use crate::model::{Field, Meaning, Notes, Wire};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::text::{Paragraph, Text, capitalized, known, said, sentence, uncapitalized};
use crate::wire::{none_of, on_wire, place, seen};
use skylight_idl::ast::Level;
use skylight_idl::layout::ItemType;
use skylight_idl::words::{TypeKind, Who};

/// An item of a list, and the name of the field that it is about.
#[derive(Clone, Debug)]
pub(crate) struct FieldItem {
    pub(crate) name: String,
    pub(crate) text: Text,
}

impl FieldItem {
    pub(crate) fn as_item(&self) -> Text {
        said!("- ", &self.text)
    }
}

/// The words of a message that belong to a field: its size, its count, and the offset of a text.
pub(crate) fn about_length<'m, 'c>(
    field: &Field<'_>,
    message: &'m [Field<'c>],
) -> impl Iterator<Item = &'m Field<'c>> {
    let offset = (field.wire == Wire::Text).then(|| offset_of(field));
    let name = field.name.clone();
    message.iter().filter(move |other| {
        other.counts == Some(name.as_str()) || offset.as_deref() == Some(&other.name)
    })
}

/// The name of the word with the offset of a text.
pub(crate) fn offset_of(text: &Field<'_>) -> String {
    format!("{}_offset", text.name)
}

/// The names of the definitions in a type: its own, and that of the unit between the `<` and the `>`.
pub(crate) fn names_of_type<'t>(ty: &'t ItemType<'_>) -> Vec<&'t str> {
    match ty {
        ItemType::Named(name) => vec![name],
        ItemType::With(name, argument) => [vec![*name], names_of_type(argument)].concat(),
        ItemType::Number(_) | ItemType::Bool(_) | ItemType::Plain(_) => Vec::new(),
    }
}

impl<'c> Context<'c> {
    /// What a field means, and how we know.
    pub(crate) fn meaning(
        &self,
        field: &Field<'_>,
        home: &str,
        names: &FieldNames,
    ) -> Result<Text, Problem> {
        let said = known(self.meaning_alone(field, home, names)?, &field.evidence);
        match &field.note {
            Some(note) => Ok(said!(said, " ", self.text(note, home, names)?)),
            None => Ok(said),
        }
    }

    /// The same without how we know it, and without the note.
    pub(crate) fn meaning_alone(
        &self,
        field: &Field<'_>,
        home: &str,
        names: &FieldNames,
    ) -> Result<Text, Problem> {
        match &field.meaning {
            Meaning::Known(text) | Meaning::Ignored(text) => self.text(text, home, names),
            Meaning::Unknown(text) => self.not_understood(text, home, names),
            Meaning::Untold => Ok(self.untold(field).into()),
        }
    }

    /// A link to the type of a field, and to the unit in it, if they have definitions and are wanted.
    pub(crate) fn link_of_type(
        &self,
        field: &Field<'_>,
        home: &str,
        is_wanted: impl Fn(&str) -> bool,
    ) -> Result<Option<String>, Problem> {
        let names = field.ty.iter().flat_map(names_of_type);
        let links = names
            .filter(|name| is_wanted(name))
            .map(|name| self.link(name, home));
        let links = links.collect::<Result<Vec<_>, _>>()?;
        Ok((!links.is_empty()).then(|| links.join(" of ")))
    }

    /// The meaning of a field without a text. What its number counts, or that it is a yes or no, is with its place.
    pub(crate) fn untold(&self, field: &Field<'_>) -> String {
        let definition = self.definition(field.kind);
        let is_unit = definition.is_some_and(|definition| definition.kind == TypeKind::Unit);
        let is_yes_or_no = matches!(field.ty, Some(ItemType::Bool(_)));
        let kind = if is_unit || is_yes_or_no {
            ""
        } else {
            field.kind
        };
        sentence(&field.name, kind, field.is_list)
    }

    pub(crate) fn not_understood(
        &self,
        text: &Text,
        home: &str,
        names: &FieldNames,
    ) -> Result<Text, Problem> {
        if text.is_empty() {
            return Ok(Text::from("Not understood.").showing_all(text));
        }
        let text = self.text(text, home, names)?;
        Ok(said!("Not understood: ", uncapitalized(text)))
    }

    /// Where a field is and what was seen there, and the same of the words that only say how long it is and where. `ours` is its
    /// type in Rust, whose link the reader has already.
    pub(crate) fn layout_of(
        &self,
        field: &Field<'_>,
        message: &[Field<'_>],
        home: &str,
        names: &FieldNames,
        ours: Option<&str>,
    ) -> Result<Text, Problem> {
        let mut at = format!("{}, {}", place(&field.at), on_wire(field)?);
        let ours = names_in(ours);
        let has_no_link = |kind: &str| !ours.contains(self.rust_type(kind));
        if let Some(link) = self.link_of_type(field, home, has_no_link)? {
            at += &format!(" ({link})");
        }
        let mut said = vec![Text::from(at + "."), none_of(field)?, seen(field)?];
        for other in about_length(field, message) {
            let start = format!(
                "`{}` {}, {}: ",
                other.name,
                place(&other.at),
                on_wire(other)?
            );
            said.push(said!(
                start,
                uncapitalized(self.meaning(other, home, names)?)
            ));
            said.push(seen(other)?);
        }
        Ok(Text::sentences(said))
    }

    /// The item of a list about one field, which Rust calls `name`.
    pub(crate) fn item(
        &self,
        name: &str,
        field: &Field<'_>,
        message: &[Field<'_>],
        home: &str,
        names: &FieldNames,
    ) -> Result<FieldItem, Problem> {
        let meaning = uncapitalized(self.meaning(field, home, names)?);
        let layout = self.layout_of(field, message, home, names, None)?;
        let layout = layout.reworded(capitalized);
        Ok(FieldItem {
            name: name.to_owned(),
            text: said!("`", name, "`: ", meaning, " ", layout),
        })
    }

    /// The items of a list with every field of a message, for one that is written by hand or that has no type of its own.
    pub(crate) fn described(
        &self,
        fields: &[Field<'_>],
        home: &str,
        names: &FieldNames,
    ) -> Result<Vec<FieldItem>, Problem> {
        let is_companion = |field: &Field<'_>| {
            let mut all = fields.iter();
            all.any(|each| about_length(each, fields).any(|other| other.name == field.name))
        };
        let own = fields.iter().filter(|field| !is_companion(field));
        own.map(|field| {
            let name = names.of(&field.name);
            self.item(&name, field, fields, home, names)
        })
        .collect()
    }

    /// The sections about a routine, a type or a format, after what is special to each.
    pub(crate) fn ending(
        &self,
        notes: &Notes,
        home: &str,
        names: &FieldNames,
    ) -> Result<Vec<Paragraph>, Problem> {
        /// How strong a rule is, as RFC 2119 writes it.
        const fn level_word(level: Level) -> &'static str {
            match level {
                Level::Must => "MUST",
                Level::MustNot => "MUST NOT",
                Level::Should => "SHOULD",
                Level::ShouldNot => "SHOULD NOT",
                Level::May => "MAY",
            }
        }

        let mut sections = Vec::new();
        let mut section = |title: &str, items: Vec<Text>| {
            if !items.is_empty() {
                sections.extend([Paragraph::title(title), Paragraph::Lines(items)]);
            }
        };

        let facts = notes.facts.iter().map(|fact| {
            let text = self.text(&fact.text, home, names)?;
            Ok(said!("- ", known(text, &fact.evidence)))
        });
        section("What Big Sur does", facts.collect::<Result<_, _>>()?);
        for (who, title) in [
            (Who::Client, "Rules for callers"),
            (Who::Server, "Rules for the server"),
        ] {
            let rules = notes.rules.iter().filter(|rule| rule.who == who);
            let rules = rules.map(|rule| {
                let start = format!("- The {who} {} ", level_word(rule.level.value));
                let text = self.text(&rule.text, home, names)?;
                let why = self.text(&rule.why, home, names)?;
                let said = said!(start, text, ". ", why).showing(rule.level.place);
                Ok(known(said, &rule.evidence))
            });
            section(title, rules.collect::<Result<_, _>>()?);
        }
        let unknowns = notes.unknowns.iter();
        let unknowns = unknowns.map(|text| Ok(said!("- ", self.text(text, home, names)?)));
        section("Not known", unknowns.collect::<Result<_, _>>()?);
        Ok(sections)
    }
}
