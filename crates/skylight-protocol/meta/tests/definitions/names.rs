//! What the types call the routines and fields of the definitions.
//!
//! The definitions use whole words for a reader who knows nothing yet, and Rust the names of its own types. The names in
//! the groups that `scripts/generate-protocol.py` writes are in its settings, `generate.toml`, and it puts them in
//! `generated` for the tests. They count for every message, so the tables here only have what the settings do not. A name
//! that is equal on both sides needs none. The definitions' `unknown_N` have no name to compare, and neither have the Rust
//! fields of a reply that several routines share. One of several numbers in a field has a name of its own, as `pieces`
//! says, so that two of them can't change places.

mod generated;

use std::collections::BTreeSet;

use crate::report::Report;

/// The definition's name of a routine, and the type's.
const ROUTINES: &[(&str, &str)] = &[("ConnectionGetPIDAndVersion", "ConnectionGetPidAndVersion")];

/// The definition's name of a field, and the type's, in every routine that has none of its own for it below.
const EVERYWHERE: &[(&str, &str)] = &[
    // The things that ids name. A request about one of them calls its id `id`, except a window's and a connection's.
    ("color_space", "id"),
    ("number", "id"),
    ("region", "id"),
    ("tap", "id"),
    // Structures, whose numbers are counted in Rust: a process serial number, a point and a key with its modifiers.
    ("process.high", "psn.0"),
    ("process.low", "psn.1"),
    ("psn.high", "psn.0"),
    ("psn.low", "psn.1"),
    ("x", "point.0"),
    ("y", "point.1"),
    ("character", "key.0"),
    ("key", "key.1"),
    ("modifiers", "key.2"),
    // Words that Rust or this project uses for something else.
    ("against", "relative"),
    ("events", "mask"),
    ("operation", "op"),
    ("time", "event_time"),
];

/// The same in one routine, where the definition's field has this name in the type and no other.
const IN_ROUTINE: &[(&str, &str, &str)] = &[
    (
        "AddStructuralRegionOfType",
        "y_points_up",
        "origin_at_bottom",
    ),
    ("AddWindowToWindowMovementGroup", "parent", "wid"),
    ("AddWindowToWindowMovementGroup", "window", "member"),
    ("AddWindowToWindowOrderingGroup", "place", "ordering"),
    ("CompleteServiceReq", "result", "zero"),
    ("CopySessionClientDictionary", "session", "audit_session"),
    ("CopySessionClientDictionary", "user", "uid"),
    ("CreateApplication", "session", "constants.0"),
    ("CreateWindow", "owner", "connection"),
    ("GetConnectionProperty", "key", "name"),
    ("GetKeyFocusProcess", "valid", "has_focus"),
    ("GetWindowBackingInfo", "page", "info"),
    ("GetWindowSnappingRects2", "max_displays", "max_screens"),
    ("GetWindowSnappingRects2", "max_rectangles", "max_rects"),
    ("NewConnectionPort", "id", "cid"),
    ("PackagesSetWindowConstraints", "height", "size.1"),
    ("PackagesSetWindowConstraints", "max_height", "max.1"),
    ("PackagesSetWindowConstraints", "max_width", "max.0"),
    ("PackagesSetWindowConstraints", "min_height", "min.1"),
    ("PackagesSetWindowConstraints", "min_width", "min.0"),
    ("PackagesSetWindowConstraints", "width", "size.0"),
    ("PlaceTap", "tap", "port"),
    (
        "ReenableUpdateForConnectionSync",
        "coalescing",
        "coalescing_port",
    ),
    ("RegisterColorSpace", "plist", "color_space"),
    ("RemoveWindowFromWindowMovementGroup", "parent", "wid"),
    ("RemoveWindowFromWindowMovementGroup", "window", "member"),
    ("SessionDeathWatchPort", "watch", "port"),
    ("SetConnectionProperty", "value", "plist"),
    ("SetDockRectWithReason", "dock.height", "rect.3"),
    ("SetDockRectWithReason", "dock.orientation", "orientation"),
    ("SetDockRectWithReason", "dock.reason", "reason"),
    ("SetDockRectWithReason", "dock.width", "rect.2"),
    ("SetDockRectWithReason", "dock.x", "rect.0"),
    ("SetDockRectWithReason", "dock.y", "rect.1"),
    ("SetKeyTranslationTable", "layout", "table"),
    ("SetWindowListAlpha", "opacity", "alpha"),
    ("SetWindowOriginRelativeToWindow", "x", "offset.0"),
    ("SetWindowOriginRelativeToWindow", "y", "offset.1"),
    ("SetWindowTransform", "transform.a", "transform.0"),
    ("SetWindowTransform", "transform.b", "transform.1"),
    ("SetWindowTransform", "transform.c", "transform.2"),
    ("SetWindowTransform", "transform.d", "transform.3"),
    ("SetWindowTransform", "transform.tx", "transform.4"),
    ("SetWindowTransform", "transform.ty", "transform.5"),
    ("ShowCursor", "reset", "force"),
    ("WindowSetShadowProperties", "properties", "plist"),
];

/// The entries of the tables above that something needed.
#[derive(Default)]
pub struct Names {
    routines: BTreeSet<usize>,
    everywhere: BTreeSet<usize>,
    in_routine: BTreeSet<usize>,
}

impl Names {
    /// Whether `ours` is what the types call the routine `theirs` of the definitions.
    pub fn routine(&mut self, ours: &str, theirs: &str) -> bool {
        ours == theirs || find(ROUTINES, &(theirs, ours), &mut self.routines)
    }

    /// Whether `ours` is what the type of `routine` calls the field `theirs` of its definition.
    pub fn field(&mut self, routine: &str, ours: &str, theirs: &str) -> bool {
        if theirs.starts_with("unknown_") {
            return true;
        }
        let own = |&&(known, field, _): &&(&str, &str, &str)| (known, field) == (routine, theirs);
        if let Some((_, _, name)) = generated::IN_ROUTINE.iter().find(own) {
            return ours == *name;
        }
        if IN_ROUTINE.iter().any(|entry| own(&entry)) {
            return find(IN_ROUTINE, &(routine, theirs, ours), &mut self.in_routine);
        }
        ours == theirs
            || generated::EVERYWHERE.contains(&(theirs, ours))
            || find(EVERYWHERE, &(theirs, ours), &mut self.everywhere)
    }

    /// Report the entries that nothing needed. The generator does that for its own.
    pub fn finish(&self, report: &mut Report) {
        unused(ROUTINES, &self.routines, report);
        unused(EVERYWHERE, &self.everywhere, report);
        unused(IN_ROUTINE, &self.in_routine, report);
    }
}

fn find<T: PartialEq>(table: &[T], entry: &T, used: &mut BTreeSet<usize>) -> bool {
    let found = table.iter().position(|known| known == entry);
    used.extend(found);
    found.is_some()
}

fn unused(table: &[impl std::fmt::Debug], used: &BTreeSet<usize>, report: &mut Report) {
    for (index, entry) in table.iter().enumerate() {
        if !used.contains(&index) {
            report.problem("names.rs", format!("nothing needs {entry:?}: remove it"));
        }
    }
}
