//! The name, the type and the codec of a field: the usual ones, or those that the settings have for it.

use skylight_idl::layout::number_size;
use skylight_idl::value::Value;
use skylight_idl::words::{NumberType, PlainType, Word};

use super::{FieldDocs, Reader, RustField};
use crate::model::{Field, Wire};
use crate::names::is_nameless;
use crate::problem::Problem;
use crate::rust_types::Rule;
use crate::settings::words;
use crate::wire::value_of_none;

/// The places in a codec that take the most that a field can have, and the number that means that there is none.
const MAX: &str = "{max}";
const NONE: &str = "{none}";

/// What a field usually has, or why it has none, and the settings that say so. They count as needed only if the field has none of
/// its own.
struct Usual<'c> {
    value: Result<String, String>,
    rules: Vec<Rule<'c>>,
}

impl<'c> Reader<'_, 'c> {
    /// One field of a definition.
    pub(super) fn one(&mut self, field: &'c Field<'c>) -> Result<RustField<'c>, Problem> {
        /// The field's own value or the usual one, which it can't have as its own.
        fn choose(
            path: &str,
            key: &str,
            own: Option<&str>,
            usual: Usual<'_>,
        ) -> Result<String, Problem> {
            let Usual { value, rules } = usual;
            let Some(own) = own else {
                for (table, name) in rules {
                    table.words(&name);
                }
                let missing = |why| Problem::new(format!("{path}: it needs a `{key}`: {why}"));
                return value.map_err(missing);
            };
            if value.is_ok_and(|value| value == own) {
                let message = format!("{path}.{key}: that is what it would be anyway");
                return Err(Problem::new(message));
            }
            Ok(own.to_owned())
        }

        let theirs = field.name.as_str();
        let settings = self.settings(theirs);
        let path = self.path(theirs);
        let own_name = settings.and_then(|settings| words(settings.name.as_ref()));
        let own_kind = settings.and_then(|settings| words(settings.kind.as_ref()));
        let own_codec = settings.and_then(|settings| words(settings.codec.as_ref()));

        let name = Usual {
            value: Ok(theirs.to_owned()),
            rules: Vec::new(),
        };
        let name = choose(&path, "name", own_name, name)?;
        let kind = choose(&path, "type", own_kind, self.usual_type(field))?;
        let usual = self.usual_codec(field);
        // A setting can have the limit of the definition too.
        let own_codec = own_codec.map(|codec| self.with_limits(field, codec));
        let own_codec = own_codec.transpose();
        let own_codec =
            own_codec.map_err(|why| Problem::new(format!("{path}.codec: it has {why}")))?;
        let codec = match usual {
            Some(usual) => Some(choose(&path, "codec", own_codec.as_deref(), usual)?),
            None => own_codec,
        };
        if is_nameless(theirs) {
            self.names.call_nameless(self.routine, theirs, &name);
        } else {
            self.names
                .call(self.routine, theirs, &name, own_name.is_some())?;
        }
        let docs = FieldDocs::One {
            field,
            kind: Some(kind.clone()),
            doc: settings.and_then(|settings| words(settings.doc.as_ref())),
        };
        Ok(RustField {
            name,
            kind,
            codec,
            docs,
        })
    }

    fn usual_type(&self, field: &Field<'c>) -> Usual<'c> {
        let ty = field.ty.as_ref().ok_or_else(|| "it has none".to_owned());
        let item = match ty.and_then(|ty| self.context.our_type(ty)) {
            Ok(item) => item,
            Err(why) => {
                return Usual {
                    value: Err(why),
                    rules: Vec::new(),
                };
            }
        };
        let name = item.name;
        Usual {
            value: Ok(match field.times {
                Some(times) => format!("[{name}; {times}]"),
                None if field.is_list => format!("Vec<{name}>"),
                None if field.none.is_some() => format!("Option<{name}>"),
                None => name,
            }),
            rules: item.rules,
        }
    }

    /// The usual codec of a field that needs one.
    fn usual_codec(&self, field: &Field<'c>) -> Option<Usual<'c>> {
        let key = match &field.wire {
            Wire::Text => "text",
            Wire::Memory if field.is_list => "memory_list",
            Wire::Memory => "memory",
            // Memory with a definition, and not only bytes.
            Wire::Bytes if field.kind != PlainType::Bytes.word() => "blob",
            Wire::Bytes => "bytes",
            _ if field.is_list => "list",
            _ if field.none.is_some() => "none",
            _ => return None,
        };
        let codecs = &self.context.settings.codecs;
        let codec = codecs.peek(key);
        let codec = codec.ok_or_else(|| format!("`codecs` has no `{key}`"));
        Some(Usual {
            value: codec.and_then(|codec| self.with_limits(field, codec)),
            rules: vec![(codecs, key.to_owned())],
        })
    }

    /// A codec with the numbers of the definition in it.
    fn with_limits(&self, field: &Field<'c>, codec: &str) -> Result<String, String> {
        let mut filled = codec.to_owned();
        if codec.contains(MAX) {
            let max = field.most(self.message);
            let max = max.ok_or_else(|| format!("a `{MAX}`, and the definition has no `max`"))?;
            filled = filled.replace(MAX, &max.to_string());
        }
        if codec.contains(NONE) {
            let bits = |(value, number)| match value {
                Value::Integer(integer) => {
                    let all = u64::MAX >> (64 - 8 * number_size(number));
                    u64::try_from(integer & i128::from(all)).ok()
                }
                Value::Float(float) if number == NumberType::F32 => {
                    Some((float as f32).to_bits().into())
                }
                Value::Float(float) => Some(float.to_bits()),
                Value::Text(_) | Value::List(_) => None,
            };
            let none = value_of_none(field).and_then(bits).map(|bits| match bits {
                0..10 => bits.to_string(),
                _ => format!("{bits:#x}"),
            });
            let none =
                none.ok_or_else(|| format!("a `{NONE}`, and the definition has no `none`"))?;
            filled = filled.replace(NONE, &none);
        }
        Ok(filled)
    }
}
