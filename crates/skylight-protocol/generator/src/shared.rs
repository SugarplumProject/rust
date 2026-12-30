//! The documentation of what several messages share: the types and the formats of the definitions.

mod formats;
mod types;

use indexmap::IndexMap;
use skylight_idl::words::TypeKind;

use crate::context::Context;
use crate::links::BOOK;
use crate::model::Type;
use crate::problem::Problem;
use crate::settings::words;
use crate::text::{Paragraph, listing, snake};

/// One of the two kinds of definitions that a type of ours can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Type,
    Format,
}

/// One of our types.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct OurType<'c> {
    /// The crate that it is in, as a subject names it.
    pub(crate) home: String,
    pub(crate) name: &'c str,
}

/// The definitions that one of our types stands for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Definitions<'c>(Vec<(Kind, &'c str)>);

impl<'c> Definitions<'c> {
    /// The type, if it is all that there is.
    pub(crate) fn only_type(&self) -> Option<&'c str> {
        match *self.0 {
            [(Kind::Type, name)] => Some(name),
            _ => None,
        }
    }
}

/// What is written about one of them. A type of ours can be both a type and a format, and starts with what both are.
#[derive(Debug, Default)]
struct Section {
    intro: Vec<Paragraph>,
    rest: Vec<Paragraph>,
}

/// The crate of a module, as a subject names it.
pub(crate) fn crate_of(module: &str) -> Option<String> {
    let name = module.split("::").next().unwrap_or(module);
    if name == "sugarplum_models" {
        return Some("models".to_owned());
    }
    let group = name.strip_prefix("sugarplum_skylight_protocol")?;
    if group.is_empty() {
        return Some("meta".to_owned());
    }
    Some(group.strip_prefix('_')?.replace('_', "-"))
}

/// Where each type and format of the definitions is described, without those that only the book has.
pub(crate) fn our_types<'c>(
    context: &Context<'c>,
) -> Result<IndexMap<OurType<'c>, Definitions<'c>>, Problem> {
    let mut found = IndexMap::<_, Definitions<'c>>::new();
    let settings = context.settings;
    let types = context.model.types.keys().map(|name| (Kind::Type, *name));
    let formats = context.model.formats.keys();
    let formats = formats.map(|name| (Kind::Format, *name));
    for (kind, name) in types.chain(formats) {
        if settings.only_in_book.use_name(name) {
            continue;
        }
        if kind == Kind::Type && context.is_foreign(name) {
            settings.types.words(name);
            continue;
        }
        let ours = match kind {
            Kind::Type => Some(context.rust_type(name)),
            Kind::Format => settings.formats.words(name),
        };
        let ours = ours.and_then(|name| {
            let home = crate_of(context.module(name)?)?;
            Some(OurType { home, name })
        });
        let Some(ours) = ours else {
            let kind = match kind {
                Kind::Type => "types",
                Kind::Format => "formats",
            };
            let message = format!(
                "{kind}.{name}: no type of ours is that, so it needs one in `use`, or to be in `only_in_book`"
            );
            return Err(Problem::new(message));
        };
        // Naming it here is what the setting is for.
        settings.types.words(name);
        settings.units.words(name);
        context.use_type(ours.name);
        found.entry(ours).or_default().0.push((kind, name));
    }
    Ok(found)
}

/// The definition of a type of ours, if the generator writes it: a number, or a structure. If not, only its documentation is
/// generated, and the settings say why.
pub(crate) fn generated<'c>(context: &Context<'c>, name: &str) -> Option<&'c Type<'c>> {
    let definition = context.definition(name)?;
    let is_declared = matches!(
        definition.kind,
        TypeKind::Id | TypeKind::Quantity | TypeKind::Enum | TypeKind::Flags | TypeKind::Struct
    );
    let settings = context.settings.numbers.get(name);
    let is_by_hand = || settings.is_some_and(|settings| words(settings.by_hand.as_ref()).is_some());
    (is_declared && !is_by_hand()).then_some(definition)
}

/// The documentation of a type of ours. One that `is_generated` has its fields and its named values there.
pub(crate) fn docs(
    context: &Context<'_>,
    definitions: &Definitions<'_>,
    home: &str,
    is_generated: bool,
) -> Result<Vec<Paragraph>, Problem> {
    /// The address of the entry in the book.
    fn page_of(context: &Context<'_>, kind: Kind, name: &str) -> Result<String, Problem> {
        if kind == Kind::Type {
            return Ok(format!(
                "{BOOK}/reference/types.html#{}",
                name.to_lowercase()
            ));
        }
        let page = context.settings.book.words(name);
        let page =
            page.ok_or_else(|| Problem::new(format!("book.{name}: the format has no page")))?;
        let place = snake(name).replace('_', "-");
        Ok(format!("{BOOK}/reference/{page}.html#{place}"))
    }

    let Definitions(definitions) = definitions;
    let (mut intro, mut rest, mut pages) = (Vec::new(), Vec::new(), Vec::new());
    for (kind, name) in definitions {
        let section = match kind {
            Kind::Type => types::section(context, name, home, is_generated)?,
            Kind::Format => formats::section(context, name, home)?,
        };
        intro.extend(section.intro);
        // What is special to the format is before the facts about the type.
        rest.splice(0..0, section.rest);
        pages.push(format!("[{name}]({})", page_of(context, *kind, name)?));
    }
    intro.extend(rest);
    let pages = listing(&pages, "and");
    intro.push(Paragraph::one(format!("In the book: {pages}.")));
    Ok(intro)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_is_in_a_crate() {
        for (module, wanted) in [
            ("sugarplum_models::input", Some("models")),
            ("sugarplum_skylight_protocol::request", Some("meta")),
            ("sugarplum_skylight_protocol_menu_bar", Some("menu-bar")),
            ("std::time", None),
        ] {
            assert_eq!(crate_of(module).as_deref(), wanted, "{module}");
        }
    }
}
