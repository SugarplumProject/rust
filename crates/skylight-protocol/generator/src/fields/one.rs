//! The name, the type and the codec of a field: the usual ones, or those that the settings have for it.

use skylight_idl::layout::{ItemType, OnWire, number_size};
use skylight_idl::value::Value;
use skylight_idl::words::{NumberType, PlainType, TypeKind, Word};

use super::{FieldDocs, Reader, RustField};
use crate::context::Context;
use crate::model::{Field, Wire, Wired};
use crate::names::is_nameless;
use crate::problem::Problem;
use crate::rust_types::Rule;
use crate::settings::words;
use crate::wire::value_of_none;

/// The places in a codec that take the most that a field can have, the number that means that there is none, and how many bytes one
/// unit of its count stands for.
const MAX: &str = "{max}";
const NONE: &str = "{none}";
const UNIT: &str = "{unit}";
/// The type of bytes that stay as they are.
const BYTES: &str = "Vec<u8>";

/// What the fields of a message or of a structure usually have.
#[derive(Clone, Copy)]
struct Usuals<'g, 'c> {
    context: &'g Context<'c>,
    /// All of its fields.
    fields: &'c [Field<'c>],
}

/// What Rust calls a field: as the definition does, except for the one name that is a keyword.
fn usual_name(theirs: &str) -> &str {
    if theirs == "type" { "kind" } else { theirs }
}

/// What a field usually has, or why it has none, and the settings that say so. They count as needed only if the field has none of
/// its own.
struct Usual<'c> {
    value: Result<String, String>,
    rules: Vec<Rule<'c>>,
}

impl Usual<'_> {
    /// It is what the field has.
    fn take(self) -> Result<String, String> {
        for (table, name) in self.rules {
            table.words(&name);
        }
        self.value
    }
}

/// The fields of a structure in Rust, which have all that is usual.
pub(crate) fn of_structure<'c>(
    context: &Context<'c>,
    name: &str,
    fields: &'c [Field<'c>],
) -> Result<Vec<RustField<'c>>, Problem> {
    let usuals = Usuals { context, fields };
    let in_rust = fields.iter().map(|field| {
        if field.name.is_empty() {
            let message = "a field of a structure needs a name";
            return Err(context.model.places.problem(field.evidence.place, message));
        }
        let problem = |why| Problem::new(format!("types.{name}.{}: {why}", field.name));
        let kind = usuals.kind(field).take().map_err(problem)?;
        let codec = usuals.codec(field, &kind).map(Usual::take).transpose();
        let codec = codec.map_err(problem)?;
        Ok(RustField {
            name: usual_name(&field.name).to_owned(),
            docs: FieldDocs {
                field,
                kind: Some(kind.clone()),
                doc: None,
            },
            kind,
            codec,
        })
    });
    in_rust.collect()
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
            let Some(own) = own else {
                let missing = |why| Problem::new(format!("{path}: it needs a `{key}`: {why}"));
                return usual.take().map_err(missing);
            };
            if usual.value.is_ok_and(|value| value == own) {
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

        let usuals = Usuals {
            context: self.context,
            fields: self.message,
        };
        let name = Usual {
            value: Ok(usual_name(theirs).to_owned()),
            rules: Vec::new(),
        };
        let name = choose(&path, "name", own_name, name)?;
        let kind = choose(&path, "type", own_kind, usuals.kind(field))?;
        let usual = usuals.codec(field, &kind);
        // A setting can have the limit of the definition too.
        let own_codec = own_codec.map(|codec| usuals.with_limits(field, codec));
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
            self.names.call(self.routine, theirs, &name)?;
        }
        let docs = FieldDocs {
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
}

impl<'c> Usuals<'_, 'c> {
    /// The type of a field.
    fn kind(self, field: &Field<'c>) -> Usual<'c> {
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

    /// The codec of a field that needs one, for its type in Rust.
    fn codec(self, field: &Field<'c>, kind: &str) -> Option<Usual<'c>> {
        let is_size = |field: &Field<'_>| {
            let counter = field.counter(self.fields);
            counter.is_some_and(|counter| counter.is_size)
        };
        let is_structure = |field: &Field<'_>| {
            let item = field.ty.as_ref().and_then(|item| item.name());
            let item = item.and_then(|name| self.context.definition(name));
            item.is_some_and(|item| item.kind == TypeKind::Struct)
        };
        let key = match &field.wire {
            Wire::Text => "text",
            Wire::Memory if field.is_list && kind == BYTES => "memory_units",
            Wire::Memory if field.is_list && is_size(field) => "memory_sized",
            Wire::Memory if field.is_list && is_structure(field) => "memory_structures",
            Wire::Memory if field.is_list => "memory_list",
            Wire::Memory => "memory",
            // Memory with a definition, and not only bytes.
            Wire::Bytes if field.kind != PlainType::Bytes.word() && kind != BYTES => "blob",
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
    fn with_limits(self, field: &Field<'c>, codec: &str) -> Result<String, String> {
        /// The bytes of one item on the wire, if it is a number or a structure.
        fn item_size(context: &Context<'_>, item: &ItemType<'_>) -> Option<u64> {
            if let ItemType::Number(number) = item {
                return Some(number_size(*number));
            }
            match context.definition(item.name()?)?.wired {
                Wired::Struct(size) => Some(size),
                Wired::Other {
                    wire: Wire::Numbers(OnWire::One(number)),
                    ..
                } => Some(number_size(number)),
                Wired::Other { .. } | Wired::Varies => None,
            }
        }

        let mut filled = codec.to_owned();
        if codec.contains(MAX) {
            let max = field.most(self.fields);
            let max = max.ok_or_else(|| format!("a `{MAX}`, and the definition has no `max`"))?;
            filled = filled.replace(MAX, &max.to_string());
        }
        if codec.contains(UNIT) {
            let unit = match (field.counter(self.fields), &field.ty) {
                (Some(counter), _) if counter.is_size => Some(1),
                (_, Some(item)) => item_size(self.context, item),
                (_, None) => None,
            };
            let unit = unit.ok_or_else(|| {
                format!("a `{UNIT}`, and nothing says how large one item is on the wire")
            })?;
            filled = filled.replace(UNIT, &unit.to_string());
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
