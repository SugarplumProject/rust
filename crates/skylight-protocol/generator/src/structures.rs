//! Our types for the structures of the definitions that messages hold: the fields, and with `structure!` how they are read and
//! written.

use crate::context::Context;
use crate::declarations::{BASE, Fields, derives};
use crate::fields::of_structure;
use crate::model::Type;
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::roots::Part;
use crate::text::{Paragraph, Text, as_comment, said};

/// The declaration of our type `ours`, whose documentation is `docs`.
pub(crate) fn part<'c>(
    context: &Context<'c>,
    definition: &'c Type<'c>,
    (name, ours): (&str, &str),
    home: &str,
    docs: &[Paragraph],
) -> Result<Part, Problem> {
    let names = FieldNames::default();
    let fields = Fields {
        context,
        message: &definition.fields,
        home,
        names: &names,
    };
    let body = of_structure(context, name, &definition.fields)?;
    let mut imports = fields.imports(&body)?;
    imports.insert(format!("{BASE}::structure"));
    let mut lines = vec![as_comment(docs, 4)];
    // The macro derives `Copy`, which a structure always is.
    lines.extend(derives(context, &["Eq"], &body));
    lines.push(format!("    {ours} {{").into());
    lines.extend(fields.body(&body)?);
    Ok(Part {
        text: said!("structure! {\n", Text::joined(lines, "\n"), "\n    }\n}"),
        imports,
        declares: Some(ours.to_owned()),
    })
}
