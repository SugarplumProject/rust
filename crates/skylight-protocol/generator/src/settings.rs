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
        codecs: Table<Setting<Words>>,
        names: Table<Setting<Words>>,
        joined: Table<Setting<Join>>,
        not: Table<Names>,
        events: Option<Events>,
        routines: Table<RoutineSettings>,
        topics: Table<Setting<Words>>,
        formats: Table<Setting<Words>>,
        shared: Table<Table<Setting<Words>>>,
        /// The parts of the definitions that are in no documentation, each with the reason.
        unsaid: Table<Setting<Words>>,
    }

    /// The enum that decodes the requests of some crates.
    CallGroup {
        crates: Option<Setting<Vec<String>>>,
        group: Option<Setting<Words>>,
        about: Option<Setting<Words>>,
    }

    /// What the documentation of an event needs.
    Events {
        names: Table<Setting<Words>>,
        groups: Table<Setting<Words>>,
        docs: Table<Setting<Words>>,
    }

    /// The settings of one routine.
    RoutineSettings {
        name: Option<Setting<Words>>,
        client: Option<Setting<Words>>,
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
        names: Option<Setting<Vec<String>>>,
        kind "type": Option<Setting<Words>>,
        codec: Option<Setting<Words>>,
        doc: Option<Setting<Words>>,
        /// Whether the fields of a structure are in its place.
        split: Option<Setting<bool>>,
        /// The port that our server always sends.
        constant: Option<Setting<Words>>,
    }
}

/// Several fields of a message that are one in Rust.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Join {
    pub(crate) fields: Vec<String>,
    each: Each,
    #[serde(rename = "type")]
    pub(crate) kind: Words,
    pub(crate) doc: Option<Words>,
}

/// The types of the fields: one for all, or a list.
#[derive(Clone, Debug, Deserialize)]
#[serde(
    untagged,
    expecting = "`each` is a type, or a list with the type of each field"
)]
enum Each {
    One(String),
    List(Vec<String>),
}

impl Join {
    /// Whether these are the types that the fields should have.
    pub(crate) fn has_types<'k>(&self, kinds: impl ExactSizeIterator<Item = &'k str>) -> bool {
        match &self.each {
            Each::One(kind) => {
                kinds.len() == self.fields.len() && kinds.into_iter().all(|each| each == kind)
            }
            Each::List(all) => kinds.eq(all),
        }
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
        let mut joins: Vec<_> = self
            .joined
            .iter()
            .map(|(name, join)| (format!("joined.{name}"), join))
            .collect();
        for (routine, settings) in self.routines.iter() {
            for (name, join) in settings.joined.iter() {
                joins.push((format!("routines.{routine}.joined.{name}"), join));
            }
            let tables = [
                ("request", &settings.request),
                ("reply_fields", &settings.reply_fields),
            ];
            for (table, fields) in tables {
                for (field, settings) in fields.iter() {
                    if settings.name.is_some() && settings.names.is_some() {
                        let path = format!("routines.{routine}.{table}.{field}");
                        let message = "it can't have both `name` and `names`";
                        return Err(Problem::new(format!("{path}: {message}")));
                    }
                }
            }
        }
        match joins.iter().find(|(_, join)| join.peek().fields.is_empty()) {
            Some((path, _)) => Err(Problem::new(format!("{path}: it needs `fields`"))),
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
