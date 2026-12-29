//! The name, the type and the codec of a field: the usual ones, or those that the settings have for it.

use std::borrow::Cow;

use super::{FieldDocs, Part, Reader, RustField};
use crate::model::{Field, Wire};
use crate::names::is_nameless;
use crate::problem::Problem;
use crate::settings::{Setting, Table, Words, words};
use crate::wire::is_number;

/// The most bytes of a text that the codec `Name` takes.
const NAME_MAX: i128 = 128;

/// What a field usually has, and the setting that says so. It counts as needed only if the field has none of its own.
struct Usual<'c> {
    value: Option<Cow<'c, str>>,
    rule: Option<(&'c Table<Setting<Words>>, String)>,
}

impl<'c> Reader<'_, 'c> {
    /// One field of a definition, which is several in Rust if it has `names`.
    pub(super) fn one(&mut self, part: &Part<'c>) -> Result<Vec<RustField<'c>>, Problem> {
        /// The field's own value or the usual one, which it can't have as its own.
        fn choose<'c>(
            path: &str,
            key: &str,
            own: Option<&'c str>,
            usual: Usual<'c>,
        ) -> Result<Option<Cow<'c, str>>, Problem> {
            let Usual { value, rule } = usual;
            let Some(own) = own else {
                if let Some((table, name)) = rule {
                    table.words(&name);
                }
                return Ok(value);
            };
            if value.as_deref() == Some(own) {
                let message = format!("{path}.{key}: that is what it would be anyway");
                return Err(Problem::new(message));
            }
            Ok(Some(Cow::Borrowed(own)))
        }

        let field = &*part.field;
        let theirs = field.name.as_str();
        let settings = self.settings(theirs);
        let path = self.path(theirs);
        let own_name = settings.and_then(|settings| words(settings.name.as_ref()));
        let own_names = settings.and_then(|settings| settings.names.as_ref());
        let own_names = own_names.map(Setting::get);
        let own_kind = settings.and_then(|settings| words(settings.kind.as_ref()));
        let own_codec = settings.and_then(|settings| words(settings.codec.as_ref()));

        let everywhere = &self.context.settings.names;
        let name = Usual {
            value: match everywhere.peek(theirs) {
                Some(name) => Some(Cow::Borrowed(name)),
                None if is_nameless(theirs) => None,
                None => Some(Cow::Owned(theirs.to_owned())),
            },
            rule: Some((everywhere, theirs.to_owned())),
        };
        let name = choose(&path, "name", own_name, name)?;
        let name = match (name, own_names) {
            (None, None) => return Err(Problem::new(format!("{path}: it needs a `name`"))),
            (name, _) => name,
        };
        let (kind, codec) = self.usual(field);
        let kind = choose(&path, "type", own_kind, kind)?.ok_or_else(|| {
            let message = format!(
                "{path}: no rule says its `type`, which is `{}` in the definitions",
                field.kind
            );
            Problem::new(message)
        })?;
        let codec = match codec {
            Some(codec) => {
                let codec = choose(&path, "codec", own_codec, codec)?;
                let codec = codec.and_then(|codec| match codec {
                    Cow::Borrowed(codec) => Some(codec),
                    Cow::Owned(_) => None,
                });
                Some(codec.ok_or_else(|| Problem::new(format!("{path}: it needs a `codec`")))?)
            }
            None => own_codec,
        };

        let names = match (own_names, &name) {
            (Some(names), _) => names.clone(),
            (None, Some(name)) => vec![name.to_string()],
            (None, None) => Vec::new(),
        };
        let times = field.times.unwrap_or(1);
        if u64::try_from(names.len()) != Ok(times) {
            let message = format!("{path}: it is {times} numbers, and needs as many `names`");
            return Err(Problem::new(message));
        }
        if is_nameless(theirs) {
            self.names
                .call_nameless(self.routine, theirs, names.clone());
        } else {
            let name = name.as_deref().unwrap_or(theirs);
            self.names
                .call(self.routine, theirs, name, own_name.is_some())?;
            for (at, member) in self.context.fields_of(field.kind).iter().enumerate() {
                let theirs = format!("{theirs}.{}", member.name);
                let ours = format!("{name}.{at}");
                self.names.call(self.routine, &theirs, &ours, true)?;
            }
        }
        let docs = FieldDocs::One {
            part: Box::new(part.clone()),
            kind: Some(kind.clone()),
            doc: settings.and_then(|settings| words(settings.doc.as_ref())),
        };
        let fields = names.into_iter().map(|name| RustField {
            name,
            kind: kind.clone(),
            codec,
            docs: docs.clone(),
        });
        Ok(fields.collect())
    }

    /// The usual type of a field, and its codec if it needs one. The most that a list or bytes in the body can hold is part of the
    /// codec, so there is no usual one for them.
    fn usual(&self, field: &Field<'c>) -> (Usual<'c>, Option<Usual<'c>>) {
        let settings = self.context.settings;
        let of_type = settings.types.peek(field.kind);
        let is_ours = is_number(field.kind) || self.context.module(field.kind).is_some();
        let kind = Usual {
            value: of_type
                .or_else(|| is_ours.then_some(field.kind))
                .map(Cow::Borrowed),
            rule: Some((&settings.types, field.kind.to_owned())),
        };
        let codec = |name: Option<&str>| Usual {
            value: name
                .and_then(|name| settings.codecs.peek(name))
                .map(Cow::Borrowed),
            rule: name.map(|name| (&settings.codecs, name.to_owned())),
        };
        if field.wire == Wire::Text {
            let kind = Usual {
                value: Some(Cow::Borrowed("String")),
                rule: None,
            };
            return (
                kind,
                Some(codec((field.max == Some(NAME_MAX)).then_some("text"))),
            );
        }
        let codec = if field.is_memory() {
            codec(Some(if field.is_list {
                "memory_list"
            } else {
                "memory"
            }))
        } else if field.is_list || field.wire == Wire::Bytes {
            codec(None)
        } else {
            return (kind, None);
        };
        let kind = Usual {
            value: kind.value.map(|kind| {
                if field.is_list {
                    Cow::Owned(format!("Vec<{kind}>"))
                } else {
                    kind
                }
            }),
            ..kind
        };
        (kind, Some(codec))
    }
}
