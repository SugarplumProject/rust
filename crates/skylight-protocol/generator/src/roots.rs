//! The `_generated` module of each crate: what is generated for it, in the modules of the crate itself.
//!
//! `lib.rs` includes one file, `_generated.rs`, which declares the others as its modules. Each source file imports the module with its own
//! name, such as `crate::_generated::lists::requests`. The documentation of a type that is written by hand is an arm of a macro in that
//! file, `doc!(NAME)`.

use std::collections::{BTreeMap, BTreeSet};

use crate::declarations::grouped;
use crate::problem::Problem;
use crate::text::{Text, said};
use crate::{CRATES, Files, GENERATED, HEADER, add_file};

/// Something generated, and what it needs.
#[derive(Default)]
pub(crate) struct Part {
    pub(crate) text: Text,
    /// The paths that it imports.
    pub(crate) imports: BTreeSet<String>,
    /// The type that it declares, which others in the same module need no import for.
    pub(crate) declares: Option<String>,
}

#[derive(Default)]
struct Module {
    parts: Vec<Part>,
    /// When it is there, as an attribute.
    condition: Option<&'static str>,
}

/// What is generated for one crate.
#[derive(Default)]
struct Root {
    /// The modules by their paths. The one of the root is empty.
    modules: BTreeMap<String, Module>,
    /// The documentation of the types that are written by hand, by their names.
    texts: Vec<(String, Text)>,
}

/// The `_generated` modules, by the crates as subjects name them.
#[derive(Default)]
pub(crate) struct Roots(BTreeMap<String, Root>);

impl Roots {
    pub(crate) fn add_text(&mut self, home: &str, name: &str, text: Text) {
        let root = self.0.entry(home.to_owned()).or_default();
        root.texts.push((name.to_owned(), text));
    }

    pub(crate) fn add(&mut self, home: &str, module: &str, part: Part) {
        self.module(home, module).parts.push(part);
    }

    /// Has a module only where this attribute allows it.
    pub(crate) fn set_condition(&mut self, home: &str, module: &str, condition: &'static str) {
        self.module(home, module).condition = Some(condition);
    }

    /// A module, which is there from now on, and so are those that it is in.
    fn module(&mut self, home: &str, module: &str) -> &mut Module {
        let root = self.0.entry(home.to_owned()).or_default();
        for (end, _) in module.match_indices("::") {
            root.modules.entry(module[..end].to_owned()).or_default();
        }
        root.modules.entry(module.to_owned()).or_default()
    }

    pub(crate) fn files(mut self, files: &mut Files) -> Result<(), Problem> {
        /// The folder with the source files of a crate that a subject names, or of `models`.
        fn source_folder(home: &str) -> String {
            match home {
                "models" => "crates/models/src".to_owned(),
                _ => format!("{CRATES}/{home}/src"),
            }
        }

        /// The macro with the documentation of the types that are written by hand. An import can't give it the name `doc` where it is declared as
        /// that, because the attribute is called so too.
        fn doc_macro(texts: &[(String, Text)]) -> Text {
            if texts.is_empty() {
                return Text::default();
            }
            let mut text = Text::from(
                "\n/// The documentation of a type that is written by hand, by its name.\nmacro_rules! text {\n",
            );
            for (name, docs) in texts {
                text += said!(
                    format!("    ({name}) => {{\n        r##\""),
                    docs.clone(),
                    "\"##\n    };\n"
                );
            }
            text += "}\npub(crate) use text as doc;\n";
            text
        }

        for (home, root) in &mut self.0 {
            root.modules.entry(String::new()).or_default();
            let folder = source_folder(home);
            for (path, module) in &root.modules {
                let mut text = module.text(&root.children(path));
                if path.is_empty() {
                    text += doc_macro(&root.texts);
                    add_file(files, format!("{folder}/{GENERATED}.rs"), text)?;
                } else {
                    let path = path.replace("::", "/");
                    add_file(files, format!("{folder}/{GENERATED}/{path}.rs"), text)?;
                }
            }
        }
        Ok(())
    }
}

impl Root {
    /// The declarations of the modules in one.
    fn children(&self, parent: &str) -> String {
        let children = self.modules.iter().filter_map(|(path, module)| {
            let name = if parent.is_empty() {
                path
            } else {
                path.strip_prefix(parent)?.strip_prefix("::")?
            };
            if name.is_empty() || name.contains("::") {
                return None;
            }
            let condition = module.condition.map(|condition| format!("{condition}\n"));
            let condition = condition.unwrap_or_default();
            Some(format!("{condition}pub(crate) mod {name};\n"))
        });
        children.collect()
    }
}

impl Module {
    fn text(&self, children: &str) -> Text {
        let own: BTreeSet<_> = self
            .parts
            .iter()
            .filter_map(|part| part.declares.as_deref())
            .collect();
        let is_own = |path: &str| {
            path.starts_with("crate::")
                && path
                    .rsplit("::")
                    .next()
                    .is_some_and(|name| own.contains(name))
        };
        let imports = self.parts.iter().flat_map(|part| &part.imports);
        let imports = imports.filter(|path| !is_own(path)).cloned().collect();
        let start = [grouped(&imports), children.trim_end().to_owned()];
        let start = start
            .into_iter()
            .filter(|text| !text.is_empty())
            .map(Text::from);
        let parts = self.parts.iter().map(|part| part.text.clone());
        let all = [Text::from(HEADER)].into_iter().chain(start).chain(parts);
        said!(Text::joined(all, "\n\n"), "\n")
    }
}
