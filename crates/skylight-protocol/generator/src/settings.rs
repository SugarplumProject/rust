//! What the definitions don't say, because it is only about Rust: `crates/skylight-protocol/generate.toml`.

mod value;

pub(crate) use value::{Names, Setting, Table, Words};

use serde::Deserialize;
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
        names: Table<Setting<Words>>,
        not: Table<Names>,
        events: Option<Events>,
        routines: Table<RoutineSettings>,
        topics: Table<Setting<Words>>,
        formats: Table<Setting<Words>>,
        shared: Table<Table<Setting<Words>>>,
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

    /// The settings of one type that is a number.
    NumberSettings {
        by_hand: Option<Setting<Words>>,
        doc: Option<Setting<Words>>,
    }

    /// What the documentation of an event needs.
    Events {
        names: Table<Setting<Words>>,
        docs: Table<Setting<Words>>,
    }

    /// The settings of one routine.
    RoutineSettings {
        name: Option<Setting<Words>>,
        by_hand: Option<Setting<Words>>,
        reply_by_hand: Option<Setting<Words>>,
        reply: Option<Setting<Words>>,
        doc: Option<Setting<Words>>,
        request: Table<FieldSettings>,
        reply_fields: Table<FieldSettings>,
        joined: Table<Setting<Join>>,
    }

    /// The settings of one field.
    FieldSettings {
        name: Option<Setting<Words>>,
        kind "type": Option<Setting<Words>>,
        codec: Option<Setting<Words>>,
        doc: Option<Setting<Words>>,
        /// The port that our server always sends.
        constant: Option<Setting<Words>>,
    }
}

/// Several fields of a message that are one in Rust.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Join {
    pub(crate) fields: Vec<String>,
    /// The type of each, as the definition writes it.
    each: Vec<String>,
    #[serde(rename = "type")]
    pub(crate) kind: Words,
    pub(crate) doc: Option<Words>,
}

impl Join {
    /// Whether these are the types that the fields should have.
    pub(crate) fn has_types(&self, types: impl Iterator<Item = String>) -> bool {
        types.eq(self.each.iter().cloned())
    }
}

impl Settings {
    /// Reads the file, and checks what is wrong in every use of it.
    pub(crate) fn parse(source: &Source) -> Result<Self, Problem> {
        let settings: Self = toml::from_str(source.text()).map_err(|error| {
            let span = error.span().unwrap_or_default();
            Problem::at(source, Span::new(span.start, span.end), error.message())
        })?;
        settings.check()?;
        Ok(settings)
    }

    fn check(&self) -> Result<(), Problem> {
        let routines = self.routines.iter();
        let mut joins = routines.flat_map(|(routine, settings)| {
            let joins = settings.joined.iter();
            joins.map(move |(name, join)| (routine, name, join))
        });
        match joins.find(|(.., join)| join.peek().fields.is_empty()) {
            Some((routine, name, _)) => {
                let path = format!("routines.{routine}.joined.{name}");
                Err(Problem::new(format!("{path}: it needs `fields`")))
            }
            None => Ok(()),
        }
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
