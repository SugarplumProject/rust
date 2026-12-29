//! What the types call the routines and fields of the definitions.
//!
//! The definitions use whole words for a reader who knows nothing yet, and Rust the names of its own types. Those are in the
//! settings of `sugarplum-skylight-protocol-generator`, `generate.toml`, and it puts them in `generated` for the tests. They count
//! for the hand-written messages too. A name that is equal on both sides needs none. The definitions' `unknown_N` have no
//! name to compare, and neither have the Rust fields of a reply that several routines share. One of several numbers in a
//! field is called after its place, as `pieces` says, so that two of them can't change places.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/tests/definitions/names/generated.rs"
    ));
}

/// Whether `ours` is what the types call the routine `theirs` of the definitions.
pub fn is_routine(ours: &str, theirs: &str) -> bool {
    ours == theirs || generated::ROUTINES.contains(&(theirs, ours))
}

/// Whether `ours` is what the type of `routine` calls the field `theirs` of its definition.
pub fn is_field(routine: &str, ours: &str, theirs: &str) -> bool {
    if theirs.starts_with("unknown_") {
        return true;
    }
    let own = |theirs| {
        let mut of_routine = generated::IN_ROUTINE.iter();
        let own = of_routine.find(|(known, field, _)| (*known, *field) == (routine, theirs));
        own.map(|(_, _, name)| *name)
    };
    let is_name = |ours, theirs| {
        own(theirs).map_or_else(
            || ours == theirs || generated::EVERYWHERE.contains(&(theirs, ours)),
            |name| ours == name,
        )
    };
    // A number of a field is called after its place, unless the field is one with others in the type.
    match (ours.split_once('.'), theirs.split_once('.')) {
        (Some((ours, at)), Some((theirs, place))) => at == place && is_name(ours, theirs),
        _ => is_name(ours, theirs),
    }
}
