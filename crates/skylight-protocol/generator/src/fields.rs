//! Which fields a declared message has in Rust: their names, types and codecs, and what is written about them.

mod one;

pub(crate) use one::of_structure;

use skylight_idl::definitions::Way;
use skylight_idl::words::Right;

use crate::context::{Context, fields_setting, setting_name};
use crate::describe::offset_of;
use crate::model::{Field, Meaning, Wire};
use crate::names::{FieldNames, Names};
use crate::problem::Problem;
use crate::settings::{FieldSettings, words};
use crate::text::{Paragraph, capitalized, said};
use crate::wire::is_number;

/// The fields of a message as its declaration has them.
#[derive(Debug)]
pub(crate) struct Declared<'c> {
    pub(crate) ports: Vec<Port<'c>>,
    /// The body in the order of the wire. A list, a text or memory is where its count is.
    pub(crate) body: Vec<RustField<'c>>,
}

/// A port, which is in a section of its own.
#[derive(Debug)]
pub(crate) struct Port<'c> {
    pub(crate) name: &'c str,
    pub(crate) right: Right,
    pub(crate) docs: FieldDocs<'c>,
}

/// A field in Rust.
#[derive(Debug)]
pub(crate) struct RustField<'c> {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) codec: Option<String>,
    pub(crate) docs: FieldDocs<'c>,
}

/// What is written about a field, which has to wait for Rust's names of all others. `kind` is its type in Rust, if it has one.
#[derive(Clone, Debug)]
pub(crate) struct FieldDocs<'c> {
    field: &'c Field<'c>,
    kind: Option<String>,
    doc: Option<&'c str>,
}

/// Looks at a message and notes what Rust calls its fields.
struct Reader<'g, 'c> {
    context: &'g Context<'c>,
    names: &'g mut Names,
    routine: &'c str,
    way: Way,
    /// All fields of the message.
    message: &'c [Field<'c>],
}

/// The fields of a message that is declared.
pub(crate) fn declared<'c>(
    context: &Context<'c>,
    names: &mut Names,
    routine: &'c str,
    way: Way,
) -> Result<Declared<'c>, Problem> {
    let mut reader = Reader {
        context,
        names,
        routine,
        way,
        message: context.routine(routine)?.fields(way),
    };
    reader.read()
}

impl<'c> Reader<'_, 'c> {
    fn settings(&self, field: &str) -> Option<&'c FieldSettings> {
        let settings = self.context.settings.routine(self.routine)?;
        fields_setting(settings, self.way).get(field)
    }

    /// The path of the settings of a field.
    fn path(&self, field: &str) -> String {
        let (routine, message) = (self.routine, setting_name(self.way));
        format!("routines.{routine}.{message}.{field}")
    }

    fn problem(&self, field: Option<&str>, message: &str) -> Problem {
        let field = field.map_or_else(String::new, |field| format!(".{field}"));
        Problem::new(format!("{}.{}{field}: {message}", self.routine, self.way))
    }

    fn read(&mut self) -> Result<Declared<'c>, Problem> {
        let message = self.message;
        let is_offset = |field: &Field<'_>| {
            let mut texts = message.iter().filter(|each| each.wire == Wire::Text);
            texts.any(|text| offset_of(text) == field.name)
        };
        let (mut ports, mut body, mut counted) = (Vec::new(), Vec::new(), Vec::new());
        for field in message {
            if let Wire::Port(right) = field.wire {
                ports.push(self.port(field, right)?);
            } else if let Some(held) = field.counts {
                let its_field = message.iter().find(|each| each.name == held);
                let its_field = its_field.ok_or_else(|| {
                    self.problem(Some(&field.name), &format!("there is no field `{held}`"))
                })?;
                counted.push(held);
                body.push(its_field);
            } else if field.is_memory() || is_offset(field) || counted.contains(&&*field.name) {
                // It is where its count is, or belongs to the text.
            } else if matches!(field.meaning, Meaning::Ignored(_)) {
                let message = "there is no rule for a field that is ignored";
                return Err(self.problem(Some(&field.name), message));
            } else {
                body.push(field);
            }
        }
        let memory = message.iter().filter(|field| field.is_memory());
        let memory: Vec<_> = memory.map(|field| field.name.as_str()).collect();
        if let Some(missing) = memory.iter().find(|name| !counted.contains(name)) {
            return Err(self.problem(Some(missing), "no field has its count"));
        }
        let counted = counted.into_iter().filter(|name| memory.contains(name));
        if !memory.iter().copied().eq(counted) {
            let message = "the descriptors are in another order than their counts, and Rust would read them in that";
            return Err(self.problem(None, message));
        }
        Ok(Declared {
            ports,
            body: body
                .into_iter()
                .map(|field| self.one(field))
                .collect::<Result<_, _>>()?,
        })
    }

    fn port(&mut self, field: &'c Field<'c>, right: Right) -> Result<Port<'c>, Problem> {
        let settings = self.settings(&field.name);
        let own = settings.and_then(|settings| words(settings.name.as_ref()));
        let name = own.unwrap_or(&field.name);
        self.names
            .call(self.routine, &field.name, name, own.is_some())?;
        Ok(Port {
            name,
            right,
            docs: FieldDocs {
                field,
                kind: None,
                doc: settings.and_then(|settings| words(settings.doc.as_ref())),
            },
        })
    }
}

impl<'c> FieldDocs<'c> {
    /// The paragraphs about the field: what it means, and where it is. `message` has all fields of the definition.
    pub(crate) fn paragraphs(
        &self,
        context: &Context<'c>,
        message: &[Field<'c>],
        home: &str,
        names: &FieldNames,
    ) -> Result<Vec<Paragraph>, Problem> {
        /// What the values of an enum are, for a field that is a number in Rust: those that the text names, or all.
        fn values_of_enum(context: &Context<'_>, kind: &str, text: &str) -> String {
            use crate::model::Number;
            use skylight_idl::words::TypeKind;

            let definition = context.definition(kind);
            let Some(definition) =
                definition.filter(|definition| definition.kind == TypeKind::Enum)
            else {
                return String::new();
            };
            let named = definition.values.iter().filter_map(|value| {
                let number = match value.number {
                    Number::Integer(number) | Number::Bit(number) => number.to_string(),
                    Number::Text(text) => text.to_owned(),
                };
                Some((number, value.name?))
            });
            let named: Vec<_> = named.collect();
            let told = named
                .iter()
                .filter(|(_, name)| text.contains(&format!("`{name}`")));
            let told: Vec<_> = told.cloned().collect();
            let shown = if told.is_empty() { &named } else { &told };
            if shown.is_empty() {
                return String::new();
            }
            let said = shown
                .iter()
                .map(|(number, name)| format!("{number} is `{name}`"));
            let said = said.collect::<Vec<_>>().join(", ");
            let others = if told.is_empty() && named.len() < definition.values.len() {
                " Others have no name."
            } else {
                ""
            };
            format!(" {said}.{others}")
        }

        let Self { field, kind, doc } = self;
        let mut text = context.meaning(field, home, names)?;
        if kind.as_deref().is_some_and(is_number) {
            let values = values_of_enum(context, field.kind, text.as_str());
            text += values;
        }
        if let Some(doc) = doc {
            text = said!(text, " ", *doc);
        }
        let place = context.layout_of(field, message, home, names, kind.as_deref())?;
        let place = place.reworded(capitalized);
        Ok(vec![Paragraph::one(text), Paragraph::one(place)])
    }
}
