//! Finds what is generated and used by nothing. The module `_generated` is private, but the compiler reports nothing unused in it that a macro
//! of another crate declares, such as `request!`, and no unused arm of a macro.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use proc_macro2::TokenStream;

use super::{failed, files_below, in_crate};
use crate::Problem;

/// The generated texts and modules that no source file of their crate uses, and the files that none includes, a line for each.
///
/// # Errors
///
/// A source file can't be read.
pub fn not_used(root: &Path, files: &BTreeMap<String, String>) -> Result<Vec<String>, Problem> {
    /// Whether a module declares something itself, and not only its modules and `doc!`.
    fn has_items(text: &str) -> bool {
        let start = text.split("macro_rules!").next().unwrap_or(text);
        let declares = |line: &str| {
            line.ends_with("! {")
                || ["pub static ", "pub(crate) const ", "impl "]
                    .iter()
                    .any(|start| line.starts_with(start))
        };
        start.lines().any(declares)
    }

    /// The Rust files below a folder without their comments and spaces.
    fn sources(folder: &Path) -> Result<Vec<String>, Problem> {
        let mut sources = Vec::new();
        for path in files_below(folder)? {
            if path.extension().is_none_or(|extension| extension != "rs") {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|error| failed(&path, "read", &error))?;
            let tokens: TokenStream = text.parse().map_err(|error: proc_macro2::LexError| {
                let line = error.span().start().line;
                Problem::of_path(&path, format!("line {line} is not Rust: {error}"))
            })?;
            let text = tokens.to_string().replace(",)", ")");
            sources.push(text.split_whitespace().collect());
        }
        Ok(sources)
    }

    let mut wrong = Vec::new();
    for (path, text) in files {
        let (home, place) = in_crate(path);
        let sources = sources(&root.join(home))?;
        let is_there = |words: &str| sources.iter().any(|source| source.contains(words));
        // The others are its modules.
        let include = format!(r#"include!(concat!(env!("OUT_DIR"),"/{place}"))"#);
        if place.ends_with("_generated.rs") && !is_there(&include) {
            wrong.push(format!("{path}: no source file of {home} includes it"));
        }
        let module = match place {
            "_generated.rs" => "_generated::".to_owned(),
            _ => format!(
                "_generated::{}::",
                place.trim_end_matches(".rs").replace('/', "::")
            ),
        };
        let is_used = |import: &String| match place {
            "_generated.rs" => import == "_generated::*",
            _ => import.starts_with(&module),
        };
        if has_items(text)
            && !sources
                .iter()
                .flat_map(|source| imports(source))
                .any(|import| is_used(&import))
        {
            wrong.push(format!(
                "{path}: no source file of {home} imports `{module}*`"
            ));
        }
        // An arm of `doc!`.
        let names = text
            .lines()
            .filter_map(|line| line.strip_prefix("    (")?.strip_suffix(") => {"));
        for name in names.filter(|name| !is_there(&format!("doc!({name})"))) {
            wrong.push(format!(
                "{path}: no source file of {home} has `doc!({name})`"
            ));
        }
    }
    Ok(wrong)
}

/// What a source file imports from the module `_generated`, each with its whole path.
fn imports(source: &str) -> Vec<String> {
    fn expand(start: &str, tree: &str, paths: &mut Vec<String>) {
        let Some((more, group)) = tree.split_once('{') else {
            return paths.push(format!("{start}{tree}"));
        };
        let start = format!("{start}{more}");
        let group = group.strip_suffix('}').unwrap_or(group);
        let mut depth = 0;
        let parts = group.split(|letter| {
            depth += i32::from(letter == '{') - i32::from(letter == '}');
            letter == ',' && depth == 0
        });
        for part in parts.filter(|part| !part.is_empty()) {
            expand(&start, part, paths);
        }
    }

    let mut paths = Vec::new();
    for (at, start) in source.match_indices("use") {
        let tree = source[at + start.len()..]
            .split(';')
            .next()
            .unwrap_or_default();
        let tree = tree.strip_prefix("crate::").unwrap_or(tree);
        if tree.starts_with("_generated::") {
            expand("", tree, &mut paths);
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::empty_folder;
    use crate::files::write;

    #[test]
    fn what_nothing_uses_is_found() {
        let root = empty_folder("used");
        let sources = [
            (
                "crates/a/src/lib.rs",
                "mod _generated {\n    include!(concat!(\n        env!(\"OUT_DIR\"),\n        \"/_generated.rs\"\n    ));\n}\nuse crate::_generated::{grouped::{part::*, other::*}, used::*};\n#[doc = doc!(One)]\nstruct One;\n// doc!(Two)\n",
            ),
            (
                "crates/b/src/lib.rs",
                "// include!(concat!(env!(\"OUT_DIR\"), \"/_generated.rs\"));\n",
            ),
        ];
        write(sources, &root).expect("written");
        let items = "request! {\n}\n";
        let arms =
            "calls! {\n}\nmacro_rules! text {\n    (One) => {\n    };\n    (Two) => {\n    };\n}\n";
        let files = [
            ("crates/a/src/_generated.rs", arms),
            ("crates/a/src/_generated/empty.rs", "pub(crate) mod part;\n"),
            ("crates/a/src/_generated/empty/part.rs", items),
            ("crates/a/src/_generated/grouped/other.rs", items),
            ("crates/a/src/_generated/used.rs", items),
            ("crates/b/src/_generated.rs", ""),
        ];
        let files = files.map(|(path, text)| (path.to_owned(), text.to_owned()));
        assert_eq!(
            not_used(&root, &files.into()).expect("the files are read"),
            [
                "crates/a/src/_generated.rs: no source file of crates/a imports `_generated::*`",
                "crates/a/src/_generated.rs: no source file of crates/a has `doc!(Two)`",
                "crates/a/src/_generated/empty/part.rs: no source file of crates/a imports `_generated::empty::part::*`",
                "crates/b/src/_generated.rs: no source file of crates/b includes it",
            ]
        );
        fs::remove_dir_all(root).expect("removed");
    }

    #[test]
    fn grouped_imports_have_their_whole_paths() {
        let source = "usestd::{fmt,io};usecrate::_generated::a::{b::{C,D},e::*,*};pubuse_generated::*;usecrate::other::F;";
        let wanted = [
            "_generated::a::b::C",
            "_generated::a::b::D",
            "_generated::a::e::*",
            "_generated::a::*",
            "_generated::*",
        ];
        assert_eq!(imports(source), wanted);
    }

    #[test]
    fn a_file_that_is_not_rust_is_an_error() {
        let root = empty_folder("not-rust");
        write([("crates/a/src/lib.rs", "mod one;\nmod {")], &root).expect("written");
        let files = [("crates/a/src/_generated.rs".to_owned(), String::new())];
        let error = not_used(&root, &files.into()).expect_err("no Rust");
        assert!(error.to_string().contains("is not Rust"), "{error}");
        fs::remove_dir_all(root).expect("removed");
    }
}
