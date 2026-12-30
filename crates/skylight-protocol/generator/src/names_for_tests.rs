//! The names of fields for the tests in `meta/tests/definitions/`, which compare our types with the definitions.

use crate::HEADER;
use crate::names::Names;

pub(crate) fn file(names: &Names) -> String {
    let row = |row: &[&str]| {
        let row: Vec<_> = row.iter().map(|name| format!("{name:?}")).collect();
        format!("({}),\n", row.join(", "))
    };
    let in_routine = names.renamed();
    let in_routine = in_routine.map(|(routine, theirs, ours)| row(&[routine, theirs, ours]));
    format!(
        "{HEADER}

/// A routine, the definition's name of a field, and the type's, if that is another.
pub const IN_ROUTINE: &[(&str, &str, &str)] = &[
{}];
",
        in_routine.collect::<String>()
    )
}
