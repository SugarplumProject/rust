// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

/// The definition's name of a routine, and the type's.
pub const ROUTINES: &[(&str, &str)] = &[
("PlaceTHING", "PlaceThing"),
];

/// The definition's name of a field, and the type's, in every routine that has none of its own for it below.
pub const EVERYWHERE: &[(&str, &str)] = &[
("thing", "id"),
("x", "point.0"),
("y", "point.1"),
];

/// The same in one routine.
pub const IN_ROUTINE: &[(&str, &str, &str)] = &[
("GetThing", "color", "hue"),
("ListThings", "things", "items"),
("PlaceTHING", "frame.left", "place.0"),
("PlaceTHING", "frame.mode", "place.1"),
("PlaceTHING", "frame.size", "size"),
("PlaceTHING", "one", "both.0"),
("PlaceTHING", "tap", "port"),
("PlaceTHING", "two", "both.1"),
("SetThings", "list", "things"),
("SetThings", "pair.high", "pair.0"),
("SetThings", "pair.low", "pair.1"),
];
