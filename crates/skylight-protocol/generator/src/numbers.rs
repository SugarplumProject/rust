//! Our types for the ids, the quantities, the enums and the flags of the definitions: a number or a set of bits, with a constant for
//! each value that has a name. An enum is one too, so that a value without a name is kept.

use skylight_idl::layout::OnWire;
use skylight_idl::value::Value;
use skylight_idl::words::TypeKind;

use crate::HEADER;
use crate::context::Context;
use crate::model::{Meaning, Number, Type, TypeValue, Wire, Wired};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::settings::words;
use crate::text::{Paragraph, Text, as_comment, known, said};
use crate::wire::shown;

/// Whether the generator writes our type for a definition. If not, only its documentation is generated, and the settings say why.
pub(crate) fn is_generated(context: &Context<'_>, name: &str) -> bool {
    let kind = context.definition(name).map(|definition| definition.kind);
    let is_number = matches!(
        kind,
        Some(TypeKind::Id | TypeKind::Quantity | TypeKind::Enum | TypeKind::Flags)
    );
    let settings = context.settings.numbers.get(name);
    is_number && settings.is_none_or(|settings| words(settings.by_hand.as_ref()).is_none())
}

/// The file with our type `ours`, whose documentation is `docs`.
pub(crate) fn file(
    context: &Context<'_>,
    (name, ours): (&str, &str),
    home: &str,
    mut docs: Vec<Paragraph>,
) -> Result<Text, Problem> {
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
    let settings = context.settings.numbers.get(name);
    if let Some(doc) = settings.and_then(|settings| words(settings.doc.as_ref())) {
        docs.push(Paragraph::one(doc));
    }
    let is_flags = *kind == TypeKind::Flags;
    let indent = if is_flags { 8 } else { 4 };
    let mut constants: Vec<Text> = Vec::new();
    for value in values {
        let Some(constant) = value.name else {
            continue;
        };
        constants.push(as_comment(
            &[value_docs(context, name, value, home)?],
            indent,
        ));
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
    let docs = as_comment(&docs, 4);
    if is_flags {
        let start = format!("{HEADER}\n\nbitflags::bitflags! {{\n");
        let traits = "#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]";
        let declaration = format!("\n    {traits}\n    pub struct {ours}: {number} {{\n");
        return Ok(said!(start, docs, declaration, constants, "\n    }\n}\n"));
    }
    let start = format!("{HEADER}\n\nnewtype! {{\n");
    let declaration = format!("\n    {ours}({number})\n}}\n");
    let declared = said!(start, docs, declaration);
    if constants.as_str().is_empty() {
        return Ok(declared);
    }
    Ok(said!(
        declared,
        format!("\nimpl {ours} {{\n"),
        constants,
        "\n}\n"
    ))
}

/// What a value means, with Apple's name for it.
fn value_docs(
    context: &Context<'_>,
    name: &str,
    value: &TypeValue<'_>,
    home: &str,
) -> Result<Paragraph, Problem> {
    /// Where the first sentence ends, which says what the value is.
    fn first_sentence(text: &str) -> Option<usize> {
        let ends = text.match_indices('.').map(|(at, _)| at);
        let is_in_word = |next: char| next.is_alphanumeric() || next == '_';
        ends.into_iter()
            .find(|at| !text[at + 1..].starts_with(is_in_word))
    }

    let constant = value.name.unwrap_or_default();
    let problem = |message: String| Problem::new(format!("types.{name}: {message}"));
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
}
