//! Which type of ours a type of the definitions is, with its number and its unit.

use skylight_idl::layout::{ItemType, OnWire, number_size};
use skylight_idl::words::{NumberType, TypeKind, Word};

use crate::context::Context;
use crate::model::{Type, Wire, Wired};
use crate::settings::{Setting, Table, Words};

/// The places in a setting that take what a field says itself.
pub(crate) const NUMBER: &str = "{number}";
pub(crate) const UNIT: &str = "{unit}";

/// A setting that says a part of a type.
pub(crate) type Rule<'c> = (&'c Table<Setting<Words>>, String);

/// A type of ours, and the settings that say so. They count as needed only if the field has no type of its own.
pub(crate) struct RustType<'c> {
    pub(crate) name: String,
    pub(crate) rules: Vec<Rule<'c>>,
}

/// What is between the `<` and the `>` of a type.
#[derive(Default)]
struct Argument<'t> {
    number: Option<NumberType>,
    unit: Option<&'t str>,
}

impl<'t> Argument<'t> {
    fn of(ty: &'t ItemType<'_>) -> Result<Self, String> {
        match ty {
            ItemType::Number(number) => Ok(Self {
                number: Some(*number),
                unit: None,
            }),
            ItemType::Named(unit) => Ok(Self {
                number: None,
                unit: Some(unit),
            }),
            ItemType::With(unit, inner) => Ok(Self {
                unit: Some(unit),
                ..Self::of(inner)?
            }),
            ItemType::Bool(_) | ItemType::Plain(_) => {
                Err(format!("`{ty}` is no number and no unit"))
            }
        }
    }
}

/// The number that a type usually is.
const fn usual_number(definition: &Type<'_>) -> Option<NumberType> {
    match &definition.wired {
        Wired::Other {
            wire: Wire::Numbers(OnWire::One(number)),
            ..
        } => Some(*number),
        Wired::Other { .. } | Wired::Struct(_) | Wired::Varies => None,
    }
}

impl<'c> Context<'c> {
    /// Our type for one item of a field, or why there is none.
    pub(crate) fn our_type(&self, ty: &ItemType<'_>) -> Result<RustType<'c>, String> {
        let no_rules = |name: &str| RustType {
            name: name.to_owned(),
            rules: Vec::new(),
        };
        let (name, argument) = match ty {
            ItemType::Number(number) => return Ok(no_rules(number.word())),
            // The stubs read the low byte of one, and the whole word of the other.
            ItemType::Bool(NumberType::U8) => return Ok(no_rules("bool")),
            ItemType::Bool(NumberType::U32) => return Ok(no_rules("WideBool")),
            ItemType::Bool(_) => return Err(format!("Rust has no type for `{ty}`")),
            ItemType::Plain(plain) => (plain.word(), Argument::default()),
            ItemType::Named(name) => (*name, Argument::default()),
            ItemType::With(name, argument) => (*name, Argument::of(argument)?),
        };
        let types = &self.settings.types;
        let definition = self.definition(name);
        let is_unit = definition.is_some_and(|definition| definition.kind == TypeKind::Unit);
        let entry = match types.peek(name) {
            Some(entry) => entry,
            None if is_unit => {
                return Err(format!(
                    "`types` has no entry for the unit `{name}`, which `{ty}` needs"
                ));
            }
            None if self.module(name).is_some() => name,
            None => return Err(format!("no rule says what `{ty}` is in Rust")),
        };
        let mut rules = vec![(types, name.to_owned())];
        let mut ours = entry.to_owned();

        let usual = definition.and_then(usual_number);
        if entry.contains(NUMBER) {
            let number = argument.number.or(usual);
            let number = number
                .ok_or_else(|| format!("`{ty}` has no number for the `{entry}` in `types`"))?;
            ours = ours.replace(NUMBER, number.word());
        } else if let (Some(number), Some(usual)) = (argument.number, usual)
            && number_size(number) != number_size(usual)
        {
            // An id with another sign has the same bits, and the tests of the layouts say which those are.
            return Err(format!(
                "`{name}` is a `{usual}`, so its entry in `types` needs a `{NUMBER}` for `{ty}`"
            ));
        }
        if entry.contains(UNIT) {
            let unit = argument.unit;
            let unit =
                unit.ok_or_else(|| format!("`{ty}` has no unit for the `{entry}` in `types`"))?;
            let units = &self.settings.units;
            let of_euclid = units.peek(unit).ok_or_else(|| {
                format!("`units` has no entry for the unit `{unit}`, which `{ty}` needs")
            })?;
            rules.push((units, unit.to_owned()));
            ours = ours.replace(UNIT, of_euclid);
        }
        Ok(RustType { name: ours, rules })
    }
}
