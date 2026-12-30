// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

/// The definition's name of a routine, and the type's.
pub const ROUTINES: &[(&str, &str)] = &[
("PlaceTHING", "PlaceThing"),
];

/// A routine, the definition's name of a field, and the type's, if that is another.
pub const IN_ROUTINE: &[(&str, &str, &str)] = &[
("GetThing", "color", "hue"),
("ListThings", "things", "items"),
("PlaceTHING", "tap", "port"),
("SetThings", "list", "things"),
];
