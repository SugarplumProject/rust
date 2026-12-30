//! Definitions that the generator can't use, and what it makes of some that it can.

use crate::{Change, PART, SETTINGS, assert_problem, file};

const GET: &str = "definitions/routines/things/GetThing.sky";
const SET: &str = "definitions/routines/things/SetThings.sky";
const HAS: &str = "definitions/routines/things/HasThing.sky";
const PLACE: &str = "definitions/routines/things/PlaceTHING.sky";
const MOVE: &str = "definitions/routines/things/MoveThing.sky";
const EVENT: &str = "definitions/formats/Event.sky";
const EVENT_TYPE: &str = "definitions/types/EventType.sky";

fn requests(changes: &[Change<'_>]) -> String {
    file(changes, &format!("{PART}/requests/generated.rs"))
}

#[test]
fn a_problem_has_its_place() {
    // Of a file that can't be read, and of a text that can't be written.
    assert_problem((GET, "thing: ThingId", "thing ThingId"), "GetThing.sky:5:");
    let problem = "GetThing.sky:15:9: topics: no page of the book is about note:mood";
    assert_problem((GET, "[mode](note:mode)", "[mode](note:mood)"), problem);
}

#[test]
fn an_evidence_of_an_example_is_refused() {
    for file in [
        "definitions/vectors/Mode.toml",
        "definitions/vectors/GetThing.toml",
    ] {
        let change = (
            file,
            "from = \"recorded\"",
            "from = \"recorded\"\nevidence = \"inferred\"",
        );
        assert_problem(change, "has an evidence, and no documentation shows that");
    }
}

#[test]
fn an_event_is_described_whole() {
    for (change, wanted) in [
        (
            (EVENT, "phase: u64", "phase: f32"),
            "field 8 of an event is of a type that no recorded one has",
        ),
        (
            (EVENT_TYPE, "None. It is `0`.", "None"),
            "types.EventType: the meaning of NULL is no sentence",
        ),
    ] {
        assert_problem(change, wanted);
    }
}

#[test]
fn a_type_that_is_a_number_is_written_unless_it_is_by_hand() {
    const TYPE: &str = "crates/models/src/generated/EventType";

    // A value without a name has no constant, and the documentation of the type has it.
    let unnamed = file(
        &[(EVENT_TYPE, "GONE = 20", "_ = 20")],
        &format!("{TYPE}.rs"),
    );
    assert!(
        unnamed.contains("/// - `20`: Gone. *(recorded)*\n"),
        "{unnamed}"
    );
    assert!(!unnamed.contains("Self(20)"), "{unnamed}");
    // By hand there is only the documentation, with every value.
    let by_hand = (
        SETTINGS,
        "numbers = { ",
        "numbers = { EventType = { by_hand = \"it is odd\" }, ",
    );
    let text = file(&[by_hand], &format!("{TYPE}.txt"));
    assert!(text.contains("- `0`, `NULL` (`kNull`): "), "{text}");
    // A type that is no number is by hand anyway.
    let change = (
        SETTINGS,
        "numbers = { ",
        "numbers = { Pair = { by_hand = \"it is odd\" }, ",
    );
    assert_problem(change, "nothing needs the setting `numbers.Pair.by_hand`");
}

#[test]
fn what_a_macro_can_not_declare_is_refused() {
    for (change, wanted) in [
        (
            (
                HAS,
                "    reply {",
                "    request {\n        /// It.\n        #[recorded] port: Port<MOVE_SEND>,\n    }\n\n    reply {",
            ),
            "HasThing: `request!` can't declare ports without a body",
        ),
        (
            (
                SET,
                "#[recorded] pair: Pair",
                "/// No.\n        #[recorded, ignored] pair: Pair",
            ),
            "SetThings.request.pair: there is no rule for a field that is ignored",
        ),
        (
            (PLACE, "new: Port", "tap: Port"),
            "routines.PlaceTHING: `tap` is both `port` and `tap` in Rust",
        ),
        (
            (
                SET,
                "#[recorded] count: CountOf<list>",
                "#[recorded, plain] count: u32",
            ),
            "SetThings.request.list: no field has its count",
        ),
    ] {
        assert_problem(change, wanted);
    }
}

#[test]
fn memory_is_in_the_order_of_its_counts() {
    let swapped = [
        (SET, "CountOf<list>", "CountOf<other>"),
        (SET, "CountOf<more>", "CountOf<list>"),
        (SET, "CountOf<other>", "CountOf<more>"),
    ];
    let problems = crate::Repository::new(&swapped)
        .generate()
        .expect_err("a problem");
    let told = crate::all(&problems);
    assert!(
        told.contains("SetThings.request: the descriptors are in another order"),
        "{told}"
    );
}

#[test]
fn only_a_known_bool_of_a_byte_is_a_yes_or_no() {
    // Another type, or one that nobody understands.
    for change in [
        (HAS, "there: Bool<u8>", "there: Mode"),
        (
            HAS,
            "#[inferred] there: Bool<u8>",
            "#[inferred, plain] there: u8",
        ),
        (HAS, "#[inferred] there", "#[inferred, unknown] there"),
    ] {
        let text = requests(&[change]);
        assert!(text.contains("HasThing = 3 -> HasThingReply"), "{text}");
    }
}

#[test]
fn the_named_values_of_an_enum_are_told() {
    let change = (
        PLACE,
        "#[recorded] state",
        "/// `ON` now.\n        #[recorded] state",
    );
    let text = requests(&[change]);
    assert!(
        text.contains("/// `ON` now. *(recorded)* 1 is `ON`.\n"),
        "{text}"
    );
}

#[test]
fn bytes_have_no_type_to_name() {
    let things = "definitions/routines/things/CopyThings.sky";
    let text = requests(&[
        (things, "Memory<[ThingId]>", "Memory<bytes>"),
        (things, "CountOf", "SizeOf"),
    ]);
    let wanted =
        "`all`: the things. *(recorded)* At 28, the\n    ///   descriptor of memory. `count` at";
    assert!(text.contains(wanted), "{text}");
}

#[test]
fn a_codec_has_the_numbers_of_the_definition() {
    let text = |old: &str, new: &str| requests(&[(MOVE, old, new)]);
    for (none, wanted) in [("0", "NoneIs<0>"), ("min", "NoneIs<0>")] {
        let text = text("none = max", &format!("none = {none}"));
        assert!(text.contains(&format!("as {wanted},")), "{none}: {text}");
    }
    // A number with a sign, and the bits of a fraction.
    let text = text(
        "#[recorded] space: Steps<i32>",
        "#[recorded, none = -1] space: Steps<i32>",
    );
    assert!(
        text.contains("space: Option<Gap> as NoneIs<0xffffffff>,"),
        "{text}"
    );
    assert!(text.contains("`-1` means that there is none."), "{text}");
    let fraction = requests(&[(
        MOVE,
        "#[recorded] space: Steps<i32>",
        "#[recorded, none = max] space: Steps<f32>",
    )]);
    assert!(fraction.contains("NoneIs<0x7f7fffff>"), "{fraction}");
    let longer = requests(&[(SET, "max = 128", "max = 1024")]);
    assert!(longer.contains("key: String as Text<1024>,"), "{longer}");
}

#[test]
fn memory_is_counted_in_bytes_in_units_or_in_items() {
    let things = "definitions/routines/things/CopyThings.sky";
    // The codec is told what the definition counts.
    let codecs = (
        SETTINGS,
        "codecs = { ",
        "codecs = { memory_sized = \"Sized\", memory_units = \"Units<{unit}>\", ",
    );
    let names = (SETTINGS, "\"Several\"", "\"Several\", \"Sized\", \"Units\"");
    let sized = [codecs, names, (things, "CountOf", "SizeOf")];
    let sized = file(&sized, &format!("{PART}/replies/generated.rs"));
    assert!(sized.contains("all: Vec<ThingId> as Sized,"), "{sized}");
    // Bytes in Rust, of which each unit is one item.
    let bytes = (SETTINGS, "name = \"things\" }", "type = \"Vec<u8>\" }");
    let units = requests(&[codecs, names, bytes]);
    assert!(units.contains("list: Vec<u8> as Units<4>,"), "{units}");
}

#[test]
fn an_event_says_which_events_have_it() {
    let problem =
        "field 3 of an event doesn't say which events have it, and neither does its layout";
    assert_problem((EVENT, "    #[events = \"mouse events\"]\n", ""), problem);
}

#[test]
fn joined_fields_that_are_known_in_other_ways_each_say_so() {
    let changes = [
        (
            SETTINGS,
            "type = \"[u32; 2]\", doc = \"Two.\"",
            "type = \"[u32; 2]\"",
        ),
        (
            PLACE,
            "#[recorded, plain] one",
            "/// The one.\n        #[recorded, plain] one",
        ),
        (
            PLACE,
            "#[recorded, plain] two",
            "/// The one.\n        #[tested, plain] two",
        ),
    ];
    let text = requests(&changes);
    let wanted = "        /// The one.
        ///
        /// - `one`: the one. *(recorded)* At 64, a `u32`.
        /// - `two`: the one. *(run)* At 68, a `u32`.
";
    assert!(text.contains(wanted), "{text}");
}

#[test]
fn what_only_the_book_has_can_be_without_a_text() {
    let state = "definitions/types/State.sky";
    file(
        &[(state, "    /// Off.\n", "")],
        &format!("{PART}/requests/generated.rs"),
    );
    let mode = "definitions/types/Mode.sky";
    let problem = "Mode.sky:4:7: this value has no text";
    assert_problem((mode, "    /// On.\n", ""), problem);
    let pair = "definitions/types/Pair.sky";
    let problem = "a field needs a name for the documentation of its structure";
    assert_problem(
        (
            pair,
            "#[recorded, plain] high",
            "/// It.\n    #[recorded, plain] _",
        ),
        problem,
    );
}
