//! Settings that are missing, wrong or of no use.

use crate::{SETTINGS, assert_problem, file, generated};

#[test]
fn a_field_needs_its_settings() {
    for (old, new, wanted) in [
        (
            "Pair = ",
            "Pear = ",
            "routines.SetThings.request.pair: no rule says its `type`, which is `Pair`",
        ),
        (
            "text = \"Name\"",
            "texts = \"Name\"",
            "request.key: it needs a `codec`",
        ),
        (
            "mask = { codec = \"Inline\" }",
            "mask = { doc = \"Small.\" }",
            "request.mask: it needs a `codec`",
        ),
        (
            "name = \"mode\", ",
            "",
            "reply_fields.unknown_48: it needs a `name`",
        ),
        ("[\"a\", \"b\"]", "[\"a\"]", "it is 2 numbers"),
        (
            "\"Point\", \"ThingId\"",
            "\"ThingId\"",
            "use: no module has Point",
        ),
        (
            "list = { name",
            "list = { split = true, name",
            "SetThings.request.list.split: `ThingId` is no structure",
        ),
        (
            "tap = { name",
            "tap = { split = true, name",
            "PlaceTHING.request.tap.split: `port` is no structure",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
    }
}

#[test]
fn a_usual_value_is_not_set() {
    for (old, new, wanted) in [
        (
            "name = \"things\"",
            "name = \"list\"",
            "list.name: that is what it would be anyway",
        ),
        (
            "\"it has a list\"",
            "\"it has a list\"\nreply = \"ListThingsReply\"",
            "ListThings.reply: that is what it would be anyway",
        ),
        (
            "[routines.CountThings]",
            "[routines.HasThing]\nreply = \"bool\"\n[routines.CountThings]",
            "HasThing.reply: that is what it would be anyway",
        ),
        (
            "[routines.SetThings.request]",
            "[routines.SetThings]\nreply = \"WordsReply<Self, 1>\"\n[routines.SetThings.request]",
            "SetThings.reply: nobody sends a reply",
        ),
        (
            "mask = { codec",
            "mask = { type = \"Vec<u8>\", codec",
            "mask.type: that is what it would be anyway",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
    }
}

#[test]
fn an_unknown_setting_is_refused() {
    for (old, new, wanted) in [
        (
            "name = \"things\"",
            "nmae = \"things\"",
            "unknown field `nmae`",
        ),
        (
            "type = \"Point\", ",
            "type = \"Point\", codec = \"Name\", ",
            "unknown field `codec`",
        ),
        ("groups = {", "group = {", "unknown field `group`"),
        (
            "only_in_book",
            "only_in_books",
            "unknown field `only_in_books`",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
        // It says where that is.
        assert_problem((SETTINGS, old, new), &format!("{SETTINGS}:"));
    }
}

#[test]
fn a_setting_that_nothing_needs_is_left_over() {
    for (old, new, unused) in [
        (
            "names = { thing",
            "names = { flavor = \"taste\", thing",
            "names.flavor",
        ),
        (
            "[\"String\", \"Vec\"]",
            "[\"String\", \"Vec\", \"Map\"]",
            "not.Copy.Map",
        ),
        (
            "\"Point\", \"ThingId\"",
            "\"Point\", \"Line\", \"ThingId\"",
            "use.sugarplum_models.Line",
        ),
        (
            "[routines.GetThing.reply_fields]",
            "[routines.Gone]\nby_hand = 'so'\n[routines.GetThing.reply_fields]",
            "routines.Gone.by_hand",
        ),
        (
            "tap = { name = \"port\"",
            "tap = { constant = \"NULL\", name = \"port\"",
            "routines.PlaceTHING.request.tap.constant",
        ),
        (
            "size\" = { ",
            "size\" = { constant = \"NULL\", ",
            "routines.PlaceTHING.request.frame.size.constant",
        ),
        (
            "9 = \"TYPE\" }",
            "9 = \"TYPE\", 10 = \"TEN\" }",
            "events.names.10",
        ),
        (
            "\"EventStream\"]",
            "\"EventStream\", \"Gone\"]",
            "only_in_book.Gone",
        ),
        (
            "\"EventStream\"]",
            "\"EventStream\", \"ThingId\", \"Mode\"]",
            "book.Mode",
        ),
        (
            "\"EventStream\"]",
            "\"EventStream\", \"ThingId\", \"Mode\"]",
            "formats.Mode",
        ),
        (
            "[events]",
            "[unsaid]\n\"types.Mode.summary\" = \"It is short.\"\n[events]",
            "unsaid.types.Mode.summary",
        ),
        (
            "[events]",
            "[shared.Pair]\ngone = 'top'\n[events]",
            "shared.Pair.gone",
        ),
        (
            "[routines.CountThings]",
            "[routines.CountThings.joined.pair]\nfields = [\"a\", \"b\"]\neach = \"u32\"\ntype = \"Two\"\n[routines.CountThings]",
            "routines.CountThings.joined.pair",
        ),
    ] {
        let wanted = format!("nothing needs the setting `{unused}`");
        assert_problem((SETTINGS, old, new), &wanted);
    }
}

#[test]
fn a_reason_says_something() {
    let empty = "it is empty: it has to say something";
    for (old, new, wanted) in [
        ("\"it has a list\"", "\"\"", empty),
        (
            "[events]",
            "[unsaid]\n\"types.Mode.summary\" = \"\"\n[events]",
            empty,
        ),
        (
            "[routines.CountThings]",
            "[routines.CountThings]\nby_hand = true",
            "invalid type: boolean `true`",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
    }
}

#[test]
fn a_reply_by_hand_and_its_type_go_together() {
    for (old, new, wanted) in [
        (
            "\"WordsReply<Self, 1>\"",
            "\"Counted\"",
            "CountThings.reply: a type that is written by hand needs a `reply_by_hand`",
        ),
        (
            "\"WordsReply<Self, 1>\"",
            "\"WordsReply<Self, 1>\"\nreply_by_hand = \"so\"",
            "and one that routines share can't have it",
        ),
        (
            "old = { constant",
            "new = { constant",
            "PlaceTHING.reply: the ports with a `constant` have to be the first",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
    }
}

#[test]
fn a_join_fits_its_fields() {
    for (old, new, wanted) in [
        (
            "each = [\"i32\", \"Mode\"]",
            "each = [\"i32\"]",
            "joined.place: frame.left, frame.mode of PlaceTHING are not of the types in `each`",
        ),
        (
            "each = \"i32\"",
            "each = \"f32\"",
            "joined.point: x, y of GetThing are not of the types in `each`",
        ),
        (
            "fields = [\"x\", \"y\"], ",
            "fields = [], ",
            "joined.point: it needs `fields`",
        ),
        ("type = \"Point\", ", "", "missing field `type`"),
        (
            "names = [\"a\", \"b\"]",
            "name = \"a\", names = [\"a\", \"b\"]",
            "unknown_92: it can't have both",
        ),
        (
            ", doc = \"A place.\"",
            "",
            "joined.point: the fields of GetThing have different texts",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
    }
}

#[test]
fn every_name_is_in_one_place() {
    for (old, new, wanted) in [
        (
            "\"ListThings\"]",
            "\"ListThings\", \"Gone\"]",
            "the definitions have no routine Gone",
        ),
        (
            "\"ListThings\"]",
            "\"ListThings\", \"GetThing\"]",
            "GetThing is in both",
        ),
        (
            "\"Two\", \"WordsReply\"",
            "\"Two\", \"WordsReply\", \"WireMode\"",
            "use: WireMode is in both",
        ),
        (
            "\"group/part\" = \"page\", ",
            "",
            "book.GetThing: group/part has no page",
        ),
        (
            "SetThings = \"other\"",
            "SetThings = \"page\"",
            "book.SetThings: group/part has that page",
        ),
        (
            "\"note:mode\" = \"modes.html\"",
            "\"note:mood\" = \"modes.html\"",
            "topics: no page of the book is about note:mode",
        ),
        (
            "\"State\", \"Frame\", ",
            "\"State\", ",
            "types.Frame: no type of ours is that",
        ),
        (
            "formats = { Mode = \"WireMode\", ",
            "formats = { ",
            "formats.Mode: no type of ours is that",
        ),
        (
            ", Mode = \"formats/modes\"",
            "",
            "book.Mode: the format has no page",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
    }
}

#[test]
fn an_event_needs_its_settings() {
    for (old, new, wanted) in [
        ("3 = \"THREE\", ", "", "events.names: field 3 has no name"),
        (
            "Mouse = \"mouse events\"",
            "",
            "field 3 doesn't say which events have it, and neither does 'Mouse'",
        ),
        (
            "\"EventRecord\", \"FieldId\"",
            "\"EventRecord\"",
            "the crate connection can't name `FieldId`",
        ),
    ] {
        assert_problem((SETTINGS, old, new), wanted);
    }
}

#[test]
fn an_enum_of_requests_needs_its_settings() {
    for (new, wanted) in [
        (
            "[calls]\nGoneCall = { crates = [\"gone\"], group = \"Gone\", about = \"routine\" }\n[events]",
            "calls.GoneCall: no subject is in gone",
        ),
        (
            "[calls]\nGroupCall = { crates = [\"group\"], about = \"routine\" }\n[events]",
            "calls.GroupCall: it needs `crates`, `group` and `about`",
        ),
    ] {
        assert_problem((SETTINGS, "[events]", new), wanted);
    }
}

#[test]
fn the_requests_of_a_group_have_an_enum_of_their_own() {
    let calls = "[calls]\nGroupCall = { crates = [\"group\"], group = \"Group\", about = \"routine\" }\n[events]";
    let files = generated(&[(SETTINGS, "[events]", calls)]).files;
    let own = &files["crates/skylight-protocol/group/src/generated.rs"];
    let start = "    /// A decoded routine.\n    GroupCall -> GroupReply {\n        GetThing,\n";
    assert!(own.contains(start), "{own}");
    let all = &files["crates/skylight-protocol/meta/src/request/generated.rs"];
    assert!(all.contains("Call -> CallReply {\n    }"), "{all}");
    assert!(
        all.contains("\n        Group(GroupCall -> GroupReply),\n"),
        "{all}"
    );
}

#[test]
fn a_type_has_the_names_of_rust() {
    let shared = "[shared.Pair]\nhigh = 'top'\n[events]";
    let text = file(
        &[(SETTINGS, "[events]", shared)],
        "crates/models/src/generated/Two.txt",
    );
    assert!(text.contains("- `top`: the high."), "{text}");
}

#[test]
fn a_join_that_is_no_array_is_named_by_its_parts() {
    let change = (SETTINGS, "type = \"[u32; 2]\"", "type = \"Place\"");
    let text = file(&[change], &format!("{}/requests/generated.rs", crate::PART));
    assert!(text.contains("for `both.1` 3"), "{text}");
}
