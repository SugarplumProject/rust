//! Our types for the ids, the quantities, the enums and the flags of the definitions: a number or a set of bits, with a constant for
//! each value that has a name. An enum is one too, so that a value without a name is kept.

use std::collections::BTreeSet;

use skylight_idl::layout::OnWire;
use skylight_idl::value::Value;
use skylight_idl::words::TypeKind;

use crate::context::Context;
use crate::declarations::BASE;
use crate::model::{Meaning, Number, Type, TypeValue, Wire, Wired};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::roots::Part;
use crate::text::{Paragraph, Text, as_comment, known, said};
use crate::wire::shown;

/// The declaration of our type `ours`, whose documentation is `docs`.
pub(crate) fn part(
    context: &Context<'_>,
    (name, ours): (&str, &str),
    home: &str,
    docs: &[Paragraph],
) -> Result<Part, Problem> {
    /// Where the first sentence ends, which says what a value is.
    fn first_sentence(text: &str) -> Option<usize> {
        let ends = text.match_indices('.').map(|(at, _)| at);
        let is_in_word = |next: char| next.is_alphanumeric() || next == '_';
        ends.into_iter()
            .find(|at| !text[at + 1..].starts_with(is_in_word))
    }

    let problem = |message: String| Problem::new(format!("types.{name}: {message}"));
    let Some(Type {
        kind,
        is_hex,
        wired:
            Wired::Other {
                wire: Wire::Numbers(OnWire::One(number)),
                ..
            },
        values,
        ..
    }) = context.definition(name)
    else {
        return Err(problem(
            "it is not one number, so it needs `by_hand`".to_owned(),
        ));
    };
    // What a value means, with Apple's name for it.
    let value_docs = |constant: &str, value: &TypeValue<'_>| {
        let none = FieldNames::default();
        let mut text: Text = match &value.meaning {
            Meaning::Known(text) | Meaning::Ignored(text) => context.text(text, home, &none)?,
            Meaning::Unknown(text) => context.not_understood(text, home, &none)?,
            Meaning::Untold => return Err(problem(format!("nobody knows what {constant} means"))),
        };
        if let Some(apple) = &value.apple {
            let end = first_sentence(text.as_str());
            let end =
                end.ok_or_else(|| problem(format!("the meaning of {constant} is no sentence")))?;
            let with_apple = |text: &str| {
                let (start, rest) = text.split_at(end);
                format!("{start} (`{}`){rest}", apple.as_str())
            };
            text = text.reworded(with_apple).showing_all(apple);
        }
        Ok(Paragraph::one(known(text, &value.evidence)))
    };

    let is_flags = *kind == TypeKind::Flags;
    let indent = if is_flags { 8 } else { 4 };
    let mut constants: Vec<Text> = Vec::new();
    for value in values {
        let Some(constant) = value.name else {
            continue;
        };
        constants.push(as_comment(&[value_docs(constant, value)?], indent));
        let line = match value.number {
            Number::Bit(bit) if is_flags => format!("        const {constant} = 1 << {bit};"),
            Number::Integer(number) if !is_flags => {
                let number = shown(&Value::Integer(number), *is_hex);
                format!("    pub const {constant}: Self = Self({number});")
            }
            _ => return Err(problem(format!("{constant} is no number"))),
        };
        constants.push(line.into());
    }
    let constants = Text::joined(constants, "\n");
    let docs = as_comment(docs, 4);
    if is_flags {
        let traits = "#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]";
        let declaration = format!("\n    {traits}\n    pub struct {ours}: {number} {{\n");
        return Ok(Part {
            text: said!(
                "bitflags::bitflags! {\n",
                docs,
                declaration,
                constants,
                "\n    }\n}"
            ),
            declares: Some(ours.to_owned()),
            ..Part::default()
        });
    }
    let mut text = said!("newtype! {\n", docs, format!("\n    {ours}({number})\n}}"));
    if !constants.is_empty() {
        text += said!(format!("\n\nimpl {ours} {{\n"), constants, "\n}");
    }
    // `base` builds on `models`, so that one has a macro of its own.
    let newtype = match home {
        "models" => "crate::id::newtype".to_owned(),
        _ => format!("{BASE}::newtype"),
    };
    Ok(Part {
        text,
        imports: BTreeSet::from([newtype]),
        declares: Some(ours.to_owned()),
    })
}
