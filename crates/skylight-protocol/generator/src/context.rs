//! What everything that is generated looks up: the definitions, the settings, and which crate can name what.

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use skylight_idl::definitions::Way;

use crate::model::{At, Field, Format, Model, Routine, Type, Wire, Wired};
use crate::problem::Problem;
use crate::settings::{RoutineSettings, Settings, words};
use crate::wire::is_number;

/// The crates that each crate depends on, all as Rust names them.
pub(crate) type Reach = BTreeMap<String, BTreeSet<String>>;

/// The names that need no `use`.
const BUILT_IN: [&str; 4] = ["bool", "Self", "String", "Vec"];

pub(crate) struct Context<'c> {
    pub(crate) model: &'c Model<'c>,
    pub(crate) settings: &'c Settings,
    pub(crate) reach: Reach,
    /// The module that each of our types is in.
    modules: BTreeMap<&'c str, &'c str>,
    /// The subject of each routine that is generated, in the order of the settings.
    pub(crate) subjects: IndexMap<&'c str, &'c str>,
}

/// The name in Rust of a crate that a subject names, or of `models`.
pub(crate) fn crate_name(name: &str) -> String {
    match name {
        "models" => "sugarplum_models".to_owned(),
        "meta" => "sugarplum_skylight_protocol".to_owned(),
        _ => format!("sugarplum_skylight_protocol_{}", name.replace('-', "_")),
    }
}

/// The path of an item as a crate itself names it, which is `crate::…` for its own.
pub(crate) fn from_inside(path: &str, home: &str) -> String {
    match path.strip_prefix(&crate_name(home)) {
        Some(rest) if rest.is_empty() || rest.starts_with("::") => format!("crate{rest}"),
        _ => path.to_owned(),
    }
}

/// All names in some Rust types.
pub(crate) fn names_in<'k>(kinds: impl IntoIterator<Item = &'k str>) -> BTreeSet<&'k str> {
    let is_in_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    let words = kinds
        .into_iter()
        .flat_map(|kind| kind.split(move |letter| !is_in_word(letter)));
    let names = words.map(|word| word.trim_start_matches(|letter: char| letter.is_ascii_digit()));
    names.filter(|name| !name.is_empty()).collect()
}

/// A type without its parameters.
pub(crate) fn without_parameters(kind: &str) -> &str {
    kind.split_once('<').map_or(kind, |(name, _)| name)
}

impl<'c> Context<'c> {
    pub(crate) fn new(
        model: &'c Model<'c>,
        settings: &'c Settings,
        reach: Reach,
    ) -> Result<Self, Problem> {
        fn twice(setting: &str, name: &str, first: &str, second: &str) -> Problem {
            Problem::new(format!("{setting}: {name} is in both {first} and {second}"))
        }

        let mut modules = BTreeMap::new();
        for (module, names) in settings.modules.iter() {
            for name in names.iter() {
                if let Some(first) = modules.insert(name, module) {
                    return Err(twice("use", name, first, module));
                }
            }
        }
        let mut subjects = IndexMap::new();
        for (subject, names) in settings.subjects.iter() {
            for name in names.iter() {
                if let Some(first) = subjects.insert(name, subject) {
                    return Err(twice("subjects", name, first, subject));
                }
                if !model.routines.contains_key(name) {
                    let message =
                        format!("subjects.{subject}: the definitions have no routine {name}");
                    return Err(Problem::new(message));
                }
            }
        }
        Ok(Self {
            model,
            settings,
            reach,
            modules,
            subjects,
        })
    }

    // --- Definitions ---

    pub(crate) fn routine(&self, name: &str) -> Result<&'c Routine<'c>, Problem> {
        let routine = self.model.routines.get(name);
        routine.ok_or_else(|| Problem::new(format!("the definitions have no routine {name}")))
    }

    pub(crate) fn definition(&self, kind: &str) -> Option<&'c Type<'c>> {
        self.model.types.get(kind)
    }

    pub(crate) fn format(&self, name: &str) -> Result<&'c Format<'c>, Problem> {
        let format = self.model.formats.get(name);
        format.ok_or_else(|| Problem::new(format!("the definitions have no format {name}")))
    }

    /// The fields of a structure.
    pub(crate) fn fields_of(&self, kind: &str) -> &'c [Field<'c>] {
        self.definition(kind).map_or(&[], |kind| &kind.fields)
    }

    /// The fields of a structure that Rust has no type for, each as a field of the message, or nothing if it is not `split`.
    pub(crate) fn members(
        &self,
        routine: &str,
        way: Way,
        field: &Field<'c>,
    ) -> Result<Vec<Field<'c>>, Problem> {
        let settings = self.settings.routine(routine);
        let split = settings
            .map(|settings| fields_setting(settings, way))
            .and_then(|fields| fields.get(&field.name)?.split.as_ref());
        if !split.is_some_and(|split| *split.peek()) {
            return Ok(Vec::new());
        }
        let members = self.fields_of(field.kind);
        if members.is_empty() {
            let message = format!(
                "routines.{routine}.{}.{}.split: `{}` is no structure",
                setting_name(way),
                field.name,
                field.kind
            );
            return Err(Problem::new(message));
        }
        let members = members.iter().map(|member| Field {
            name: format!("{}.{}", field.name, member.name),
            at: At {
                offset: field.at.offset + member.at.offset,
                after: member.at.after.clone(),
            },
            wire: self.wire_of(member.kind),
            ..member.clone()
        });
        Ok(members.collect())
    }

    /// What a type is on the wire, as the member of a structure. Another structure has only its name.
    fn wire_of(&self, kind: &str) -> Wire {
        match self.definition(kind).map(|definition| &definition.wired) {
            Some(Wired::Other { wire, .. }) => wire.clone(),
            Some(Wired::Struct(_)) | None => Wire::of_word(kind),
        }
    }

    // --- Rust ---

    pub(crate) fn rust_name(&self, routine: &'c str) -> &'c str {
        let settings = self.settings.routine(routine);
        let name = settings.and_then(|settings| words(settings.name.as_ref()));
        name.unwrap_or(routine)
    }

    /// The Rust type for one of the definitions, without its parameters.
    pub(crate) fn rust_type<'k>(&self, kind: &'k str) -> &'k str
    where
        'c: 'k,
    {
        without_parameters(self.settings.types.peek(kind).unwrap_or(kind))
    }

    /// The module of one of our types.
    pub(crate) fn module(&self, name: &str) -> Option<&'c str> {
        self.modules.get(name).copied()
    }

    /// Notes that something names a type, so that its module needs it.
    pub(crate) fn use_type(&self, name: &str) {
        if let Some(names) = self
            .module(name)
            .and_then(|module| self.settings.modules.get(module))
        {
            names.use_name(name);
        }
    }

    /// The path of one of our types, as a crate names it.
    pub(crate) fn path(&self, name: &str, home: &str) -> Result<String, Problem> {
        let module = self.module(name);
        let module = module.ok_or_else(|| Problem::new(format!("use: no module has {name}")))?;
        self.use_type(name);
        Ok(format!("{}::{name}", from_inside(module, home)))
    }

    /// The paths of every type, codec and constant in some types.
    pub(crate) fn paths<'k>(
        &self,
        home: &str,
        kinds: impl IntoIterator<Item = &'k str>,
    ) -> Result<BTreeSet<String>, Problem> {
        let names = names_in(kinds).into_iter();
        let names = names.filter(|name| !BUILT_IN.contains(name) && !is_number(name));
        names.map(|name| self.path(name, home)).collect()
    }

    /// Whether a struct of these types can derive a trait.
    pub(crate) fn can_derive<'k>(
        &self,
        name: &str,
        kinds: impl IntoIterator<Item = &'k str>,
    ) -> bool {
        let Some(not) = self.settings.not.get(name) else {
            return true;
        };
        // All of them need the setting, not only the first.
        let found = names_in(kinds)
            .into_iter()
            .filter(|kind| not.use_name(kind));
        found.count() == 0
    }
}

/// The settings for the fields of one message.
pub(crate) const fn fields_setting(
    settings: &RoutineSettings,
    way: Way,
) -> &crate::settings::Table<crate::settings::FieldSettings> {
    match way {
        Way::Request => &settings.request,
        Way::Reply => &settings.reply_fields,
    }
}

/// What the settings call the fields of one message.
pub(crate) const fn setting_name(way: Way) -> &'static str {
    match way {
        Way::Request => "request",
        Way::Reply => "reply_fields",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crate_names_its_own_items_from_inside() {
        let path = "sugarplum_skylight_protocol_window::shape::Shape";
        assert_eq!(from_inside(path, "window"), "crate::shape::Shape");
        assert_eq!(from_inside(path, "meta"), path);
        assert_eq!(from_inside(path, "win"), path);
        assert_eq!(
            crate_name("menu-bar"),
            "sugarplum_skylight_protocol_menu_bar"
        );
    }

    #[test]
    fn the_names_in_a_type_are_found() {
        let names = names_in(["Vec<WindowId>", "[u32; 2]", "List<MAX_IDS>"]);
        let wanted = ["List", "MAX_IDS", "Vec", "WindowId", "u32"];
        assert_eq!(names, BTreeSet::from(wanted));
    }
}
