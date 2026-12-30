//! What the definitions don't say, because it is only about Rust: `crates/skylight-protocol/generate.toml`.

mod value;

pub(crate) use value::{Names, Setting, Table, Words};

use skylight_idl::source::{Source, Span};

use crate::problem::Problem;
use value::{Unused, keys};

keys! {
    /// The whole file. Its comments say what each setting is for.
    Settings {
        only_in_book: Names,
        subjects: Table<Names>,
        calls: Table<CallGroup>,
        book: Table<Setting<Words>>,
        modules "use": Table<Names>,
        types: Table<Setting<Words>>,
        units: Table<Setting<Words>>,
        codecs: Table<Setting<Words>>,
        not: Table<Names>,
        events: Option<Events>,
        routines: Table<RoutineSettings>,
        topics: Table<Setting<Words>>,
        formats: Table<Setting<Words>>,
        numbers: Table<NumberSettings>,
        /// The parts of the definitions that are in no documentation, each with the reason.
        unsaid: Table<Setting<Words>>,
    }

    /// The enum that decodes the requests of some crates.
    CallGroup {
        crates: Option<Setting<Vec<String>>>,
        group: Option<Setting<Words>>,
        about: Option<Setting<Words>>,
    }

    /// The settings of one type that is a number or a structure.
    NumberSettings {
        by_hand: Option<Setting<Words>>,
        doc: Option<Setting<Words>>,
    }

    /// What the documentation of an event needs.
    Events {
        docs: Table<Setting<Words>>,
    }

    /// The settings of one routine.
    RoutineSettings {
        name: Option<Setting<Words>>,
        converted: Option<Setting<Words>>,
        reply: Option<Setting<Words>>,
        doc: Option<Setting<Words>>,
        request: Table<FieldSettings>,
        reply_fields: Table<FieldSettings>,
    }

    /// The settings of one field.
    FieldSettings {
        name: Option<Setting<Words>>,
        kind "type": Option<Setting<Words>>,
        codec: Option<Setting<Words>>,
        doc: Option<Setting<Words>>,
    }
}

impl Settings {
    /// Reads the file.
    pub(crate) fn parse(source: &Source) -> Result<Self, Problem> {
        toml::from_str(source.text()).map_err(|error| {
            let span = error.span().unwrap_or_default();
            Problem::at(source, Span::new(span.start, span.end), error.message())
        })
    }

    /// The paths of all settings that nothing needed.
    pub(crate) fn unused(&self) -> Vec<String> {
        let mut unused = Vec::new();
        self.find_unused("", &mut unused);
        unused
    }

    /// The settings of a routine, if it has any.
    pub(crate) fn routine(&self, name: &str) -> Option<&RoutineSettings> {
        self.routines.get(name)
    }
}

/// The words of a setting that something needs now.
pub(crate) fn words(setting: Option<&Setting<Words>>) -> Option<&str> {
    setting.map(|setting| setting.get().as_str())
}
