//! The names of routines and fields for the tests in `meta/tests/definitions/`, which compare our types with the definitions.

use crate::HEADER;
use crate::context::Context;
use crate::names::Names;

pub(crate) fn file(context: &Context<'_>, names: &Names) -> String {
    let row = |row: &[&str]| {
        let row: Vec<_> = row.iter().map(|name| format!("{name:?}")).collect();
        format!("({}),\n", row.join(", "))
    };
    let routines = context.subjects.keys().filter_map(|theirs| {
        let ours = context.rust_name(theirs);
        (ours != *theirs).then(|| row(&[theirs, ours]))
    });
    let mut everywhere = String::new();
    for (theirs, ours) in context.settings.names.iter() {
        everywhere += &row(&[theirs, ours.peek().as_str()]);
    }
    for name in &names.joined_anywhere {
        let join = context.settings.joined.get(name);
        let fields = join.map_or(&[][..], |join| &join.get().fields);
        for (at, theirs) in fields.iter().enumerate() {
            everywhere += &row(&[theirs, &format!("{name}.{at}")]);
        }
    }
    let in_routine = names.renamed();
    let in_routine = in_routine.map(|(routine, theirs, ours)| row(&[routine, theirs, ours]));
    format!(
        "{HEADER}

/// The definition's name of a routine, and the type's.
pub const ROUTINES: &[(&str, &str)] = &[
{}];

/// The definition's name of a field, and the type's, in every routine that has none of its own for it below.
pub const EVERYWHERE: &[(&str, &str)] = &[
{everywhere}];

/// The same in one routine.
pub const IN_ROUTINE: &[(&str, &str, &str)] = &[
{}];
",
        routines.collect::<String>(),
        in_routine.collect::<String>()
    )
}
