//! The parts of the definitions that no documentation shows.

use crate::{Change, Repository, SETTINGS, all, assert_problem};

const GET: &str = "definitions/routines/things/GetThing.sky";
/// The documentation does not say where an example was recorded that was not. So this part is lost.
const LOST: Change<'_> = (
    "definitions/vectors/GetThing.toml",
    "title = \"no thing\"\nfrom = \"constructed\"\n",
    "title = \"no thing\"\nfrom = \"constructed\"\nrecording = \"one-1\"\n",
);
const PATH: &str = "routines.GetThing.vectors.1.recording";

fn left_over(changes: &[Change<'_>]) -> String {
    let generated = Repository::new(changes).generate();
    all(&generated.expect("the files are generated").left_over)
}

#[test]
fn a_lost_part_is_found_by_its_place() {
    // Another example says the same recording.
    let told = left_over(&[LOST]);
    assert!(
        told.contains(&format!(
            "no documentation shows this part of the definitions: {PATH}"
        )),
        "{told}"
    );
    assert!(told.contains("GetThing.sky:"), "{told}");
    assert_eq!(told.lines().count(), 1, "{told}");
}

#[test]
fn a_lost_part_can_have_a_reason() {
    let reason = format!("[unsaid]\n\"{PATH}\" = \"Nobody recorded it.\"\n[events]");
    let reason = (SETTINGS, "[events]", reason.as_str());
    assert_eq!(left_over(&[LOST, reason]), "");
    // Without the part, the reason is left over.
    let told = left_over(&[reason]);
    assert!(
        told.contains(&format!("nothing needs the setting `unsaid.{PATH}`")),
        "{told}"
    );
}

#[test]
fn the_same_text_twice_is_two_parts() {
    let fact = "#[binary] \"The `thing` stays. See [the notes](note:things).\",";
    let twice = format!("{fact}\n        {fact}");
    assert_eq!(left_over(&[(GET, fact, &twice)]), "");
}

#[test]
fn a_routine_that_nothing_lists_is_left_over_whole() {
    let change = (SETTINGS, "\"DrawThing\", ", "");
    assert_problem(change, "routines.DrawThing.summary");
    assert_problem(change, "routines.DrawThing.request.fields.0.evidence");
    assert_problem(
        change,
        "nothing needs the setting `routines.DrawThing.request.mask.codec`",
    );
}
