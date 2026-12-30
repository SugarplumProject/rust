//! Writes the `request!` and `reply!` declarations of the `sugarplum-skylight-protocol` crates and their documentation, from the
//! definitions of the messages in the `skylight-protocol` repository.
//!
//! The build script of each crate calls [`generate`] and writes the files of its crate to `OUT_DIR`, where the crate includes them.
//! The program of this package writes all files for a reader, or checks that nothing is left over.
//!
//! What the definitions don't say, because it is only about Rust, is in `crates/skylight-protocol/generate.toml`, which covers the
//! groups that are listed there. There is a file for the requests and one for the replies of each subject, one with the names that
//! Rust gives to fields if they are others, for the tests in `meta/tests/definitions/`, one with the table of all routines, the one with the
//! constants of `FieldId`, and those with the `calls!` of each crate, which decode the requests. An id, a quantity, an enum, flags or a structure
//! of the definitions is a type in `generated/NAME.rs`. For a type that is written by hand there is only the documentation, as
//! `generated/NAME.txt`. That is so for some numbers, for the other types and the formats of the definitions, and for a request that is
//! converted to a type of our own. One that has no type in Rust is only in the book. A message, field, type or format that no setting
//! covers is an error.
//!
//! Every text that comes from the definitions knows its place there, so what no file shows is known at the end:
//! [`Generated::left_over`].

#![forbid(unsafe_code)]

mod calls;
mod context;
mod declarations;
mod describe;
mod events;
mod fields;
pub mod files;
mod links;
mod messages;
mod model;
mod names;
mod names_for_tests;
mod numbers;
mod problem;
mod rust_types;
mod settings;
mod shared;
mod structures;
mod table;
mod text;
mod wire;

pub use problem::Problem;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use skylight_idl::folder::{self, Loaded};
use skylight_idl::layout::Layouts;
use skylight_idl::source::Source;
use skylight_idl::words::TypeKind;

use context::{Context, Reach};
use model::Model;
use problem::first_of;
use settings::{Settings, words};
use shared::OurType;
use text::{Paragraph, Text, as_file};

/// The variable that names the folder with the definitions. Their table is the `.tsv` file beside it.
pub const DEFINITIONS: &str = "SUGARPLUM_HARNESS_MIG_DEFINITIONS";
/// The variable with a hash of all inputs, because Cargo misses a change that leaves an old mtime. A build works without it.
pub const HASH: &str = "SUGARPLUM_BUILD_GENERATOR_HASH";
/// Has Cargo compile this again, for a change to the generator itself.
const _: Option<&str> = option_env!("SUGARPLUM_BUILD_GENERATOR_HASH");

const HEADER: &str = "// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.";
/// The folder of the crates that have the messages.
const CRATES: &str = "crates/skylight-protocol";
const SETTINGS: &str = "crates/skylight-protocol/generate.toml";
/// The folder of our types that are numbers or structures, and of the texts for those that are written by hand.
const TEXTS: &str = "generated";

/// Files that are being written, by their path in the repository.
type Files = BTreeMap<String, Text>;

/// Everything that is generated.
#[derive(Clone, Debug)]
pub struct Generated {
    /// The text of each file, by the path that it would have in the repository, such as
    /// `crates/skylight-protocol/window/src/lists/requests/generated.rs`.
    pub files: BTreeMap<String, String>,
    /// The files and folders that it depends on.
    pub inputs: Vec<PathBuf>,
    /// The parts of the definitions that no documentation shows, and the settings that nothing needs. A build works with them, so
    /// that somebody can change the definitions first.
    pub left_over: Vec<Problem>,
}

/// The folder with the definitions, which the environment names.
///
/// # Errors
///
/// The variable is not set.
pub fn definitions_folder() -> Result<PathBuf, Problem> {
    let name = std::env::var_os(DEFINITIONS).filter(|name| !name.is_empty());
    name.map(PathBuf::from).ok_or_else(|| {
        Problem::new(format!(
            "{DEFINITIONS} does not name the folder with the definitions of the messages: \
             run this in the development shell (`nix develop`), which sets it"
        ))
    })
}

/// The repository that a file or a folder is in.
///
/// # Errors
///
/// No folder above has the settings of the generator.
pub fn find_root(inside: &Path) -> Result<&Path, Problem> {
    let mut above = inside.ancestors();
    above
        .find(|folder| folder.join(SETTINGS).is_file())
        .ok_or_else(|| Problem::of_path(inside, format!("no folder above has {SETTINGS}")))
}

/// Generates everything from the definitions in a folder, for the repository `root`.
///
/// # Errors
///
/// What the settings or the definitions have to say first, and files that can't be read.
pub fn generate(root: &Path, definitions: &Path) -> Result<Generated, Vec<Problem>> {
    /// The crates that each crate of the workspace depends on. Its documentation can only link to those.
    fn dependencies(root: &Path, inputs: &mut Vec<PathBuf>) -> Result<Reach, Problem> {
        #[derive(Deserialize)]
        struct Manifest {
            package: Package,
            #[serde(default)]
            dependencies: toml::Table,
        }

        #[derive(Deserialize)]
        struct Package {
            name: String,
        }

        let in_rust = |name: &str| name.replace('-', "_");
        let mut reach = Reach::new();
        for folder in [root.join("crates"), root.join(CRATES)] {
            let entries = folder
                .read_dir()
                .map_err(|error| unreadable(&folder, &error))?;
            for entry in entries {
                let path = entry.map_err(|error| unreadable(&folder, &error))?.path();
                let path = path.join("Cargo.toml");
                if !path.is_file() {
                    continue;
                }
                let Manifest {
                    package,
                    dependencies,
                } = toml::from_str(&read(&path)?)
                    .map_err(|error| Problem::of_path(&path, error.message()))?;
                let dependencies: BTreeSet<_> =
                    dependencies.keys().map(|name| in_rust(name)).collect();
                reach.insert(in_rust(&package.name), dependencies);
                inputs.push(path);
            }
        }
        Ok(reach)
    }

    let mut inputs = vec![root.join(SETTINGS)];
    let settings = Settings::parse(&Source::new(SETTINGS, read(&inputs[0])?))?;
    let reach = dependencies(root, &mut inputs)?;
    let loaded = folder::load(definitions, None);
    let loaded = loaded.map_err(|problems| {
        let all = problems.iter().flat_map(Problem::of_files);
        all.collect::<Vec<_>>()
    })?;
    // A new file makes the folder newer.
    inputs.push(definitions.to_owned());
    inputs.extend(loaded.files.iter().cloned());

    let layouts = Layouts::new(&loaded.definitions);
    let model = Model::new(&layouts)?;
    let context = Context::new(&model, &settings, reach)?;
    let files = files_of(&context, &loaded)?;
    Ok(Generated {
        left_over: left_over(&context, &files),
        files: files
            .into_iter()
            .map(|(path, text)| (path, text.as_str().to_owned()))
            .collect(),
        inputs,
    })
}

fn read(path: &Path) -> Result<String, Problem> {
    std::fs::read_to_string(path).map_err(|error| unreadable(path, &error))
}

fn unreadable(path: &Path, error: &std::io::Error) -> Problem {
    Problem::of_path(path, format!("can't read this: {error}"))
}

fn add_file(files: &mut Files, path: String, text: Text) -> Result<(), Problem> {
    if files.contains_key(&path) {
        let message = format!("{path}: two things are generated as this file");
        return Err(Problem::new(message));
    }
    files.insert(path, text);
    Ok(())
}

fn files_of(context: &Context<'_>, loaded: &Loaded) -> Result<Files, Problem> {
    let mut files = Files::new();
    let names = declarations::files(context, &mut files)?;
    for (ours, definitions) in &shared::our_types(context)? {
        let OurType { home, name } = ours;
        let folder = if home == "models" {
            "crates/models".to_owned()
        } else {
            format!("{CRATES}/{home}")
        };
        let generated = definitions.only_type();
        let generated = generated.and_then(|kind| Some((kind, shared::generated(context, kind)?)));
        let mut docs = shared::docs(context, definitions, home, generated.is_some())?;
        let path = format!("{folder}/src/{TEXTS}/{name}");
        let Some((kind, definition)) = generated else {
            add_file(&mut files, path + ".txt", as_file(&docs))?;
            continue;
        };
        let settings = context.settings.numbers.get(kind);
        if let Some(doc) = settings.and_then(|settings| words(settings.doc.as_ref())) {
            docs.push(Paragraph::one(doc));
        }
        let file = if definition.kind == TypeKind::Struct {
            structures::file(context, definition, (kind, name), home, &docs)?
        } else {
            numbers::file(context, (kind, name), home, &docs)?
        };
        add_file(&mut files, path + ".rs", file)?;
    }
    calls::files(context, &mut files)?;
    let stream = format!("{CRATES}/connection/src/event_stream");
    for (path, text) in [
        (
            format!("{CRATES}/meta/tests/definitions/names/generated.rs"),
            names_for_tests::file(&names).into(),
        ),
        (
            format!("{CRATES}/base/src/table/generated.rs"),
            table::routine_table(&loaded.table)?.into(),
        ),
        (
            format!("{stream}/generated.rs"),
            events::field_constants(context)?,
        ),
        (
            format!("{stream}/shapes/generated.rs"),
            events::field_shapes(context)?,
        ),
    ] {
        add_file(&mut files, path, text)?;
    }
    Ok(files)
}

/// What no file shows, and what nothing needs.
fn left_over(context: &Context<'_>, files: &Files) -> Vec<Problem> {
    let settings = context.settings;
    let mut shown = BTreeSet::new();
    for text in files.values() {
        shown.extend(text.shown().iter().copied());
    }
    // A type that only the book has is in no documentation, and neither is what has a reason.
    let is_excepted = |path: &str| {
        let mut names = path.split('.');
        let kind = names.next();
        let is_in_book = matches!(kind, Some("types" | "formats"))
            && names.next().is_some_and(|name| {
                settings.only_in_book.contains(name) || context.is_foreign(name)
            });
        is_in_book || settings.unsaid.words(path).is_some()
    };
    let unsaid = context.model.places.iter();
    let unsaid = unsaid.filter(|(place, _)| !shown.contains(place));
    let unsaid = unsaid.filter(|(_, part)| !is_excepted(&part.path));
    let unsaid = unsaid.map(|(_, part)| {
        part.problem(format!(
            "no documentation shows this part of the definitions: {}",
            part.path
        ))
    });
    let mut left_over = first_of(unsaid.collect());
    let unused = settings.unused().into_iter().map(|path| {
        let message = format!("nothing needs the setting `{path}`, so remove it");
        Problem::of_path(Path::new(SETTINGS), message)
    });
    left_over.extend(first_of(unused.collect()));
    left_over
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample of the tests, with the files that are generated from it.
    fn with_sample(test: impl FnOnce(&Context<'_>, Files)) {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sample");
        let text = read(&sample.join("generate.toml")).expect("the settings");
        let settings = Settings::parse(&Source::new(SETTINGS, text)).expect("the settings");
        let loaded = folder::load(&sample.join("definitions"), None).expect("the definitions");
        let layouts = Layouts::new(&loaded.definitions);
        let model = Model::new(&layouts).expect("a model");
        let crates = ["connection", "group"].map(|name| {
            let models = BTreeSet::from(["sugarplum_models".to_owned()]);
            (context::crate_name(name), models)
        });
        let context = Context::new(&model, &settings, crates.into()).expect("a context");
        let files = files_of(&context, &loaded).expect("the files");
        test(&context, files);
    }

    #[test]
    fn a_part_is_shown_by_its_place_and_not_by_its_words() {
        with_sample(|context, files| {
            assert_eq!(left_over(context, &files), []);
            let mut lost = 0;
            for path in files.keys() {
                // The same words, which come from nowhere.
                let mut changed = files.clone();
                changed.insert(path.clone(), files[path].as_str().into());
                lost += left_over(context, &changed).len();
            }
            let parts = context.model.places.iter();
            let parts = parts.filter(|(_, part)| {
                !["State", "EventStream", "Page", "Place"]
                    .iter()
                    .any(|name| part.path.split('.').nth(1) == Some(name))
            });
            let parts = parts.count();
            assert!(lost > 50, "{lost} of {parts}");
            let nothing = Files::new();
            let last = left_over(context, &nothing).pop().map(|last| last.message);
            let more = format!("and {} more like the last one", parts - 20);
            assert_eq!(last, Some(more));
        });
    }
}
