//! Which fields a declared message has in Rust: their names, types and codecs, and what is written about them.

mod one;

use skylight_idl::definitions::Way;
use skylight_idl::words::Right;

use crate::context::{Context, fields_setting, setting_name};
use crate::describe::offset_of;
use crate::model::{Field, Meaning, Wire};
use crate::names::{FieldNames, Names, is_nameless};
use crate::problem::Problem;
use crate::settings::{FieldSettings, Join, Setting, Words, words};
use crate::text::{Paragraph, Text, capitalized, known, said};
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
    /// The port that our server always sends. Only one in a reply can be a constant.
    pub(crate) constant: Option<&'c str>,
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

/// What is written about a field, which has to wait for Rust's names of all others.
#[derive(Clone, Debug)]
pub(crate) enum FieldDocs<'c> {
    /// One field. `kind` is its type in Rust, if it has one.
    One {
        field: &'c Field<'c>,
        kind: Option<String>,
        doc: Option<&'c str>,
    },
    /// Several fields of the definition that are one in Rust. `doc` sums them up, or they have the same text.
    Join {
        fields: Vec<&'c Field<'c>>,
        doc: Option<&'c str>,
    },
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
            body: self.in_rust(&body)?,
        })
    }

    fn port(&mut self, field: &'c Field<'c>, right: Right) -> Result<Port<'c>, Problem> {
        let settings = self.settings(&field.name);
        let own = settings.and_then(|settings| words(settings.name.as_ref()));
        let name = own.unwrap_or(&field.name);
        self.names
            .call(self.routine, &field.name, name, own.is_some())?;
        // One in a request leaves the setting unused, which is an error of its own.
        let of_reply = settings.filter(|_| self.way == Way::Reply);
        Ok(Port {
            name,
            right,
            constant: of_reply.and_then(|settings| words(settings.constant.as_ref())),
            docs: FieldDocs::One {
                field,
                kind: None,
                doc: settings.and_then(|settings| words(settings.doc.as_ref())),
            },
        })
    }

    /// The fields as Rust has them, those that are one in Rust put together.
    fn in_rust(&mut self, body: &[&'c Field<'c>]) -> Result<Vec<RustField<'c>>, Problem> {
        let settings = self.context.settings.routine(self.routine).into_iter();
        let joins = settings.flat_map(|settings| settings.joined.iter());
        let joins: Vec<_> = joins.collect();

        let mut result = Vec::new();
        let mut rest = body;
        while let [first, others @ ..] = rest {
            let starts_with = |join: &Join| {
                let names = rest.iter().map(|field| &field.name);
                rest.len() >= join.fields.len() && names.take(join.fields.len()).eq(&join.fields)
            };
            let join = joins.iter().find(|(_, join)| starts_with(join.peek()));
            if let Some((name, join)) = join {
                let (joined, others) = rest.split_at(join.peek().fields.len());
                result.push(self.join(name, join, joined)?);
                rest = others;
            } else {
                result.push(self.one(first)?);
                rest = others;
            }
        }
        Ok(result)
    }

    /// Several fields as one.
    fn join(
        &mut self,
        name: &'c str,
        join: &'c Setting<Join>,
        fields: &[&'c Field<'c>],
    ) -> Result<RustField<'c>, Problem> {
        let join = join.get();
        let problem = |message: &str| {
            let path = format!("routines.{}.joined.{name}", self.routine);
            Problem::new(format!("{path}: {message}"))
        };
        let types = fields.iter().map(|field| field.type_in_words());
        if !join.has_types(types) || fields.iter().any(|field| field.times.is_some()) {
            let message = format!("{} are not of the types in `each`", join.fields.join(", "));
            return Err(problem(&message));
        }
        let text = |field: &Field<'_>| match &field.meaning {
            Meaning::Known(text) | Meaning::Unknown(text) => text.as_str().to_owned(),
            Meaning::Ignored(_) | Meaning::Untold => self.context.untold(field),
        };
        let first = fields.first().map(|field| text(field));
        let have_one_text = fields.iter().all(|field| Some(text(field)) == first);
        if !have_one_text && join.doc.is_none() {
            return Err(problem(
                "the fields have different texts, so it needs a `doc`",
            ));
        }
        for (at, field) in join.fields.iter().enumerate() {
            let ours = format!("{name}.{at}");
            if is_nameless(field) {
                self.names.call_nameless(self.routine, field, &ours);
            } else {
                self.names.call(self.routine, field, &ours, true)?;
            }
        }
        Ok(RustField {
            name: name.to_owned(),
            kind: join.kind.as_str().to_owned(),
            codec: None,
            docs: FieldDocs::Join {
                fields: fields.to_vec(),
                doc: join.doc.as_ref().map(Words::as_str),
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
        fn docs_of_join(
            context: &Context<'_>,
            (fields, doc): (&[&Field<'_>], Option<&str>),
            message: &[Field<'_>],
            home: &str,
            names: &FieldNames,
        ) -> Result<Vec<Paragraph>, Problem> {
            /// An item for each field, with its own meaning.
            fn items_of_join(
                context: &Context<'_>,
                fields: &[&Field<'_>],
                message: &[Field<'_>],
                home: &str,
                names: &FieldNames,
            ) -> Result<Paragraph, Problem> {
                let items = fields.iter().map(|field| {
                    let item = context.item(&field.name, field, message, home, names)?;
                    Ok(item.as_item())
                });
                Ok(Paragraph::Lines(items.collect::<Result<_, _>>()?))
            }

            let Some(first) = fields.first() else {
                return Ok(Vec::new());
            };
            let mut all = fields.iter();
            let have_one_evidence = all.all(|field| field.evidence.value == first.evidence.value);
            let has_note = fields.iter().any(|field| field.note.is_some());
            if doc.is_none() && !has_note {
                let mut text = context.meaning_alone(first, home, names)?;
                // The others have the same text, or the same name without a text.
                for field in fields {
                    if let Meaning::Known(same) | Meaning::Unknown(same) | Meaning::Ignored(same) =
                        &field.meaning
                    {
                        text = text.showing_all(same);
                    }
                }
                if have_one_evidence {
                    let text = known(text, &first.evidence);
                    let text = fields
                        .iter()
                        .fold(text, |text, field| text.showing(field.evidence.place));
                    let items = fields.iter().map(|field| {
                        let layout = context.layout_of(field, message, home, names, None)?;
                        Ok(said!("- `", &field.name, "` ", layout))
                    });
                    let items = items.collect::<Result<_, _>>()?;
                    return Ok(vec![Paragraph::one(text), Paragraph::Lines(items)]);
                }
                return Ok(vec![
                    Paragraph::one(text),
                    items_of_join(context, fields, message, home, names)?,
                ]);
            }
            let head = match doc {
                Some(doc) => doc.into(),
                None => context.meaning_alone(first, home, names)?,
            };
            Ok(vec![
                Paragraph::one(head),
                items_of_join(context, fields, message, home, names)?,
            ])
        }

        match self {
            Self::One { .. } => {
                let (meaning, place) = self.texts_of_one(context, message, home, names)?;
                Ok(vec![Paragraph::one(meaning), Paragraph::one(place)])
            }
            Self::Join { fields, doc } => {
                docs_of_join(context, (fields, *doc), message, home, names)
            }
        }
    }

    /// What one field means, and where it is. A join has several, so it has only what it means.
    pub(crate) fn texts_of_one(
        &self,
        context: &Context<'c>,
        message: &[Field<'c>],
        home: &str,
        names: &FieldNames,
    ) -> Result<(Text, Text), Problem> {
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

        let Self::One { field, kind, doc } = self else {
            return Ok(Default::default());
        };
        let mut text = context.meaning(field, home, names)?;
        if kind.as_deref().is_some_and(is_number) {
            let values = values_of_enum(context, field.kind, text.as_str());
            text += values;
        }
        if let Some(doc) = doc {
            text = said!(text, " ", *doc);
        }
        let place = context.layout_of(field, message, home, names, kind.as_deref())?;
        Ok((text, place.reworded(capitalized)))
    }
}
