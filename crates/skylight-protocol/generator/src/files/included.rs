//! Finds generated files that no source file includes. It parses the files with `syn`, so their layout makes no
//! difference. A module that a macro declares is not found.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Item, ItemMod, Lit, LitStr, Macro, Token};

use super::{failed, files_below, in_crate};
use crate::Problem;

/// The files that no source file of their crate includes, and what a source file includes that is not made, a line for each.
///
/// # Errors
///
/// A source file can't be read.
pub fn not_included(root: &Path, files: &BTreeMap<String, String>) -> Result<Vec<String>, Problem> {
    /// The tokens of the source files that a crate builds: its roots, its tests, and every module that one of them declares.
    fn built(home: &Path) -> Result<BTreeMap<PathBuf, TokenStream>, Problem> {
        let is_root = |path: &Path| path.ends_with("lib.rs") || path.ends_with("main.rs");
        let mut waiting = files_below(home)?;
        waiting.retain(|path| is_root(path));
        let mut found = BTreeMap::new();
        while let Some(path) = waiting.pop() {
            if found.contains_key(&path) {
                continue;
            }
            let text = fs::read_to_string(&path).map_err(|error| failed(&path, "read", &error))?;
            let not_rust = |error: syn::Error| {
                let line = error.span().start().line;
                Problem::of_path(&path, format!("line {line} is not Rust: {error}"))
            };
            let file = syn::parse_file(&text).map_err(not_rust)?;
            let tokens = syn::parse_str(&text).map_err(not_rust)?;
            let beside = path.parent().unwrap_or(home);
            let below = if is_root(&path) {
                beside.to_owned()
            } else {
                path.with_extension("")
            };
            let mut modules = Vec::new();
            find_modules(&file.items, beside, &below, &mut modules);
            waiting.extend(modules.into_iter().filter(|path| path.is_file()));
            found.insert(path, tokens);
        }
        Ok(found)
    }

    let name = |path: &Path| {
        path.strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    let mut crates: BTreeSet<_> = files
        .keys()
        .map(|path| in_crate(path).0.to_owned())
        .collect();
    for path in files_below(&root.join("crates"))? {
        if path.ends_with("Cargo.toml")
            && let Some(folder) = path.parent()
        {
            crates.insert(name(folder));
        }
    }
    let mut wrong = Vec::new();
    for home in crates {
        let mut included = BTreeSet::new();
        let mut not_made = Vec::new();
        let own: BTreeMap<_, _> = files
            .keys()
            .filter(|path| in_crate(path).0 == home)
            .map(|path| (in_crate(path).1, path))
            .collect();
        for (path, tokens) in built(&root.join(&home))? {
            for each in includes(tokens) {
                if !own.contains_key(each.as_str()) {
                    not_made.push(format!(
                        "{}: it includes {each}, which the generator does not make",
                        name(&path)
                    ));
                }
                included.insert(each);
            }
        }
        for (place, path) in own {
            if !included.contains(place) {
                wrong.push(format!(
                    "{path}: no source file that {home} builds includes it"
                ));
            }
        }
        wrong.extend(not_made);
    }
    Ok(wrong)
}

/// The files of the modules that these items declare, also of those in a module that is written in place. `beside` is what a
/// `#[path]` starts from, and `below` has the files of the other modules.
fn find_modules(items: &[Item], beside: &Path, below: &Path, found: &mut Vec<PathBuf>) {
    /// What the `#[path = "…"]` of a module says.
    fn path_of(module: &ItemMod) -> Option<String> {
        let mut paths = module
            .attrs
            .iter()
            .filter(|each| each.path().is_ident("path"));
        let Expr::Lit(value) = &paths.next()?.meta.require_name_value().ok()?.value else {
            return None;
        };
        match &value.lit {
            Lit::Str(path) => Some(path.value()),
            _ => None,
        }
    }

    for item in items {
        let Item::Mod(module) = item else { continue };
        let name = module.ident.unraw().to_string();
        match &module.content {
            Some((_, items)) => {
                let folder = below.join(name);
                find_modules(items, &folder, &folder, found);
            }
            None => found.push(match path_of(module) {
                Some(path) => beside.join(path),
                None => below.join(format!("{name}.rs")),
            }),
        }
    }
}

/// What a file includes from its `OUT_DIR`, also inside of attributes and other macros, whose content is only tokens.
fn includes(tokens: TokenStream) -> Vec<String> {
    let mut found = Vec::new();
    // Whether the tokens before are `include!` or `include_str!`.
    let (mut is_name, mut is_include) = (false, false);
    for token in tokens {
        if let TokenTree::Group(group) = &token {
            let included = is_include.then(|| syn::parse2::<FromOutDir>(group.stream()).ok());
            match included.flatten() {
                Some(FromOutDir(name)) => found.push(name),
                None => found.extend(includes(group.stream())),
            }
        }
        is_include = is_name && matches!(&token, TokenTree::Punct(mark) if mark.as_char() == '!');
        is_name =
            matches!(&token, TokenTree::Ident(name) if name == "include" || name == "include_str");
    }
    found
}

/// The name in `concat!(env!("OUT_DIR"), "/NAME")`.
struct FromOutDir(String);

impl Parse for FromOutDir {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let concat: Macro = input.parse()?;
        input.parse::<Option<Token![,]>>()?;
        let parts = concat.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)?;
        let mut parts = parts.iter();
        let (Some(Expr::Macro(folder)), Some(Expr::Lit(name)), None) =
            (parts.next(), parts.next(), parts.next())
        else {
            return Err(input.error("not a folder and a name"));
        };
        let is_known = concat.path.is_ident("concat")
            && folder.mac.path.is_ident("env")
            && folder.mac.parse_body::<LitStr>()?.value() == "OUT_DIR";
        match &name.lit {
            Lit::Str(name) if is_known => name
                .value()
                .strip_prefix('/')
                .map(|name| Self(name.to_owned())),
            _ => None,
        }
        .ok_or_else(|| input.error("not a file in OUT_DIR"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::empty_folder;
    use crate::files::write;

    fn included(text: &str) -> Vec<String> {
        includes(syn::parse_str(text).expect("tokens"))
    }

    #[test]
    fn an_include_is_found_in_any_layout() {
        let one = r#"include_str ! (concat ! [ env!("OUT_DIR") , "/a/One.txt" , ] , )"#;
        for text in [
            one.to_owned(),
            format!("request! {{ #[doc = {one}] struct One {{}} }}"),
            format!("const NOT: &str = \"/*\"; const ONE: &str = {one}; // */"),
        ] {
            assert_eq!(included(&text), ["a/One.txt"], "{text}");
        }
        for text in [
            format!("// {one}"),
            format!("/// {one}\nstruct One;"),
            format!("const TEXT: &str = r##\"{one}\"##;"),
            one.replace("OUT_DIR", "HOME"),
            one.replace("include_str", "other"),
            "include_str!(\"/a/One.txt\")".to_owned(),
        ] {
            assert!(included(&text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_module_is_found_in_any_layout() {
        let text = "pub(in crate::a) mod r#one\n;\n#[path = \"../two.rs\"] mod other;\nmod three { mod four; }\n/* mod five; */";
        let file = syn::parse_file(text).expect("Rust");
        let mut found = Vec::new();
        find_modules(
            &file.items,
            Path::new("src"),
            Path::new("src/a"),
            &mut found,
        );
        let expected = ["src/a/one.rs", "src/../two.rs", "src/a/three/four.rs"];
        assert_eq!(found, expected.map(PathBuf::from));
    }

    #[test]
    fn a_file_that_is_not_rust_is_an_error() {
        let root = empty_folder("not-rust");
        let files = [
            ("crates/a/Cargo.toml", ""),
            ("crates/a/src/lib.rs", "mod one;\nmod {"),
        ];
        write(files, &root).expect("written");
        let error = not_included(&root, &BTreeMap::new()).expect_err("no Rust");
        assert!(error.to_string().contains("line 2 is not Rust"), "{error}");
        fs::remove_dir_all(root).expect("removed");
    }

    #[test]
    fn a_file_is_included_where_the_crate_builds_it() {
        let root = empty_folder("included");
        let sources = [
            (
                "crates/a/src/lib.rs",
                "mod part;\npub(crate) mod deep;\n// mod lost;\n#[doc = include_str!(concat!(env!(\"OUT_DIR\"), \"/generated/One.txt\"))]\nstruct One;\n",
            ),
            (
                "crates/a/src/part.rs",
                "mod generated {\n    include!(concat!(\n        env!(\"OUT_DIR\"),\n        \"/part/generated.rs\"\n    ));\n}\n",
            ),
            (
                "crates/a/src/lost.rs",
                "include!(concat!(env!(\"OUT_DIR\"), \"/lost/generated.rs\"));\n",
            ),
            (
                "crates/a/src/deep.rs",
                "/*\ninclude!(concat!(env!(\"OUT_DIR\"), \"/generated.rs\"));\n*/\n",
            ),
            ("crates/a/tests/all/main.rs", "mod names;\n"),
            (
                "crates/a/tests/all/names.rs",
                "include!(concat!(env!(\"OUT_DIR\"), \"/tests/all/generated.rs\"));\n",
            ),
        ];
        write(sources, &root).expect("written");
        let made = |paths: &[&str]| {
            let files = paths
                .iter()
                .map(|path| (format!("crates/a/{path}"), String::new()));
            not_included(&root, &files.collect()).expect("the files are read")
        };
        let there = ["src/part/generated.rs", "tests/all/generated.rs"];
        let mut all = there.to_vec();
        all.extend([
            "src/generated/One.txt",
            "src/lost/generated.rs",
            "src/generated.rs",
        ]);
        let found = made(&all);
        let names: Vec<_> = found
            .iter()
            .filter_map(|line| line.split(':').next())
            .collect();
        assert_eq!(
            names,
            [
                "crates/a/src/generated.rs",
                "crates/a/src/lost/generated.rs"
            ]
        );
        assert_eq!(
            made(&there),
            [
                "crates/a/src/lib.rs: it includes generated/One.txt, which the generator does not make"
            ]
        );
        // Also of a crate that has no generated file left.
        write([("crates/a/Cargo.toml", "")], &root).expect("written");
        assert_eq!(made(&[]).len(), 3);
        fs::remove_dir_all(root).expect("removed");
    }
}
