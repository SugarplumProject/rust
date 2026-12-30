//! The types.

use skylight_idl::ast::{self, ValueNumber, WireItem};
use skylight_idl::layout::{ItemType, Layouts, Members, OnWire, StructField};
use skylight_idl::source::Span;
use skylight_idl::words::{AttributeWord, Evidence, LifetimeKey, NameSource, NumberType, TypeKind};

use super::field::{OF_A_FIELD, Typed, word_of};
use super::places::Site;
use super::{At, Field, Meaning, Notes, Said, Wire, misfit, values};
use crate::problem::Problem;
use crate::text::Text;

/// A type.
#[derive(Debug)]
pub(crate) struct Type<'a> {
    pub(crate) kind: TypeKind,
    pub(crate) summary: Text,
    pub(crate) evidence: Said<Evidence>,
    /// Whether its values are shown in hexadecimal.
    pub(crate) is_hex: bool,
    pub(crate) apple: Option<AppleName>,
    pub(crate) wired: Wired,
    /// The fields of a structure.
    pub(crate) fields: Vec<Field<'a>>,
    pub(crate) values: Vec<TypeValue<'a>>,
    /// What happens with all other values.
    pub(crate) others: Option<(Text, Said<Evidence>)>,
    pub(crate) life: Option<Life>,
    pub(crate) notes: Notes,
}

/// What a type is on the wire.
#[derive(Debug)]
pub(crate) enum Wired {
    /// A structure of this size.
    Struct(u64),
    /// What each use of it says, which is so for a unit and for a structure with a parameter.
    Varies,
    /// Anything else, also in the words of the definition.
    Other { wire: Wire, words: String },
}

/// What Apple calls it.
#[derive(Debug)]
pub(crate) struct AppleName {
    pub(crate) name: Text,
    pub(crate) source: Said<NameSource>,
    pub(crate) found_in: Text,
}

/// How a thing with this id comes and goes.
#[derive(Debug)]
pub(crate) struct Life {
    pub(crate) made_by: Option<Text>,
    pub(crate) ends_with: Option<Text>,
    pub(crate) after_end: Option<Text>,
    pub(crate) evidence: Said<Evidence>,
}

/// A value of an enum or a bit of flags.
#[derive(Debug)]
pub(crate) struct TypeValue<'a> {
    pub(crate) number: Number<'a>,
    pub(crate) name: Option<&'a str>,
    pub(crate) apple: Option<Text>,
    pub(crate) meaning: Meaning,
    pub(crate) evidence: Said<Evidence>,
}

/// What a value is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Number<'a> {
    Integer(i128),
    Text(&'a str),
    Bit(i128),
}

impl<'a> Type<'a> {
    pub(super) fn new(
        layouts: &Layouts<'a>,
        definition: &'a ast::Type,
        site: &mut Site<'a, '_>,
    ) -> Result<Self, Problem> {
        let ast::Type {
            front,
            kind,
            name,
            parameter,
            wire,
            members,
        } = definition;
        let at = name.span;
        // `tally` is for the tool that counts.
        site.only(
            front,
            &[
                AttributeWord::Hex,
                AttributeWord::Tally,
                AttributeWord::Apple,
                AttributeWord::Source,
                AttributeWord::FoundIn,
            ],
        )?;
        let attributes = &front.attributes;
        let apple = match (
            attributes.apple(),
            attributes.source(),
            attributes.found_in(),
        ) {
            (Some(name), Some(source), Some(found_in)) => {
                let mut site = site.at("apple");
                Some(AppleName {
                    name: site.text("name", name),
                    source: site.said("source", source, name.span),
                    found_in: site.text("where", found_in),
                })
            }
            _ => None,
        };
        let mut values_there = Vec::new();
        let (mut others, mut life) = (None, None);
        for member in values(members.as_ref()) {
            match member {
                ast::TypeMember::Value(value) => {
                    let mut site = site.at(format_args!("values.{}", values_there.len()));
                    values_there.push(TypeValue::new(value, &mut site)?);
                }
                ast::TypeMember::Others(span, front) => {
                    site.only(front, &[])?;
                    let text = site.needed_text("other_values", front, *span)?;
                    let evidence = site.evidence("other_values_evidence", front, *span)?;
                    others = Some((text, evidence));
                }
                ast::TypeMember::Lifetime(span, lifetime) => {
                    life = Some(Life::new(lifetime, *span, &mut site.at("life"))?);
                }
                // `structure` reads the fields from their layout, and `Notes::new` the others.
                ast::TypeMember::Field(_) | ast::TypeMember::Common(..) => {}
            }
        }
        let (wired, fields) = match (wire, kind, parameter) {
            (Some(wire), ..) => (Wired::new(wire), Vec::new()),
            (None, TypeKind::Unit, _) | (None, _, Some(_)) => (Wired::Varies, Vec::new()),
            (None, _, None) => structure(layouts, definition, site)?,
        };
        Ok(Self {
            kind: *kind,
            summary: site.needed_text("summary", front, at)?,
            evidence: site.evidence("evidence", front, at)?,
            is_hex: attributes.hex() == Some(true),
            apple,
            wired,
            fields,
            values: values_there,
            others,
            life,
            notes: Notes::new(definition, site)?,
        })
    }
}

/// The size of a structure, and its fields.
fn structure<'a>(
    layouts: &Layouts<'a>,
    definition: &'a ast::Type,
    site: &mut Site<'a, '_>,
) -> Result<(Wired, Vec<Field<'a>>), Problem> {
    fn struct_field<'a>(
        layouts: &Layouts<'a>,
        member: &StructField<'a>,
        definition: Span,
        site: &mut Site<'a, '_>,
    ) -> Result<Field<'a>, Problem> {
        let StructField { field, items, at } = member;
        let ast::Field {
            front,
            name,
            ty,
            // Only the field of a layout has these.
            key: _,
            values: _,
        } = field;
        site.only(front, OF_A_FIELD)?;
        // One without a name is only a problem for the documentation.
        let (name, span) = match name {
            Some(name) => (name.value.clone(), name.span),
            None => (String::new(), definition),
        };
        let typed = ty.as_ref().map(Typed::new).unwrap_or_default();
        let of_type = layouts.types.definition(&items.ty);
        let of_type = of_type.and_then(|definition| definition.front.attributes.hex());
        let wire = layouts.types.on_wire(&items.ty);
        Ok(Field {
            name,
            kind: word_of(&items.ty),
            ty: Some(items.ty.clone()),
            at: At {
                offset: *at,
                after: Vec::new(),
            },
            wire: Wire::Numbers(wire.map_err(misfit(site, span))?),
            is_list: typed.is_list,
            times: typed.times(site)?,
            is_big_endian: typed.is_big_endian,
            counts: typed.counts,
            is_size: typed.is_size,
            max: None,
            none: front
                .attributes
                .none()
                .map(|none| site.said("none", none, span)),
            meaning: Meaning::new(front, span, site),
            note: front.attributes.note().map(|note| site.text("note", note)),
            evidence: site.evidence("evidence", front, span)?,
            is_hex: front.attributes.hex().or(of_type) == Some(true),
            seen: None,
        })
    }

    let at = definition.name.span;
    let ty = ItemType::Named(&definition.name.value);
    let size = layouts.types.item_size(&ty).map_err(misfit(site, at))?;
    let members = layouts.types.members(&ty).map_err(misfit(site, at))?;
    let mut fields = Vec::new();
    if let Members::Fields(members) = members {
        for (index, member) in members.into_iter().enumerate() {
            let mut site = site.at(format_args!("fields.{index}"));
            fields.push(struct_field(layouts, &member, at, &mut site)?);
        }
    }
    Ok((Wired::Struct(size), fields))
}

impl Wired {
    fn new(wire: &ast::Wire) -> Self {
        let one = |item: &WireItem| match item {
            WireItem::Number(number) => Wire::Numbers(OnWire::One(*number)),
            WireItem::Other(name) => Wire::Word(name.value.clone()),
        };
        let (wire, words) = match wire {
            ast::Wire::One(item) => (one(item), item.word().to_owned()),
            ast::Wire::Times(item, times) => {
                let words = format!("{}[{}]", item.word(), times.value);
                let several = |number: NumberType| {
                    let times = u64::try_from(times.value).ok()?;
                    Some(Wire::Numbers(OnWire::Several(number, times)))
                };
                let several = match item {
                    WireItem::Number(number) => several(*number),
                    WireItem::Other(_) => None,
                };
                (several.unwrap_or_else(|| one(item)), words)
            }
            ast::Wire::List(item) => {
                let words = format!("{}[]", item.word());
                (Wire::Word(words.clone()), words)
            }
        };
        Self::Other { wire, words }
    }
}

impl Life {
    fn new(lifetime: &ast::Lifetime, at: Span, site: &mut Site<'_, '_>) -> Result<Self, Problem> {
        let ast::Lifetime { front, properties } = lifetime;
        site.only(front, &[])?;
        let (mut made_by, mut ends_with, mut after_end) = (None, None, None);
        for (key, text) in properties {
            match key {
                LifetimeKey::MadeBy => made_by = Some(site.text("made_by", text)),
                LifetimeKey::EndsWith => ends_with = Some(site.text("ends_with", text)),
                LifetimeKey::AfterEnd => after_end = Some(site.text("after", text)),
            }
        }
        Ok(Self {
            made_by,
            ends_with,
            after_end,
            evidence: site.evidence("evidence", front, at)?,
        })
    }
}

impl<'a> TypeValue<'a> {
    fn new(value: &'a ast::Value, site: &mut Site<'a, '_>) -> Result<Self, Problem> {
        let ast::Value {
            front,
            name,
            number,
        } = value;
        site.only(front, &[AttributeWord::Unknown, AttributeWord::Apple])?;
        let (number, at) = match number {
            ValueNumber::Integer(number) => (Number::Integer(number.value), number.span),
            ValueNumber::Text(text) => (Number::Text(&text.value), text.span),
            ValueNumber::Bit(bit) => (Number::Bit(bit.value), bit.span),
        };
        Ok(Self {
            number,
            name: name.as_ref().map(|name| name.value.as_str()),
            apple: front
                .attributes
                .apple()
                .map(|name| site.text("apple", name)),
            meaning: Meaning::new(front, at, site),
            evidence: site.evidence("evidence", front, at)?,
        })
    }
}
