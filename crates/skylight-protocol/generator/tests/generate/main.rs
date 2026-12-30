//! Generates everything from the made-up definitions in `tests/sample/`, and from ones with a change.
//!
//! `tests/sample/expected/` has the files as they are in the repository, without the `_generated` in their names, because Git should
//! have no generated file.

mod definitions;
mod left_over;
mod settings;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use sugarplum_skylight_protocol_generator::{Generated, Problem, generate};

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sample");
const SETTINGS: &str = "crates/skylight-protocol/generate.toml";
const PART: &str = "crates/skylight-protocol/group/src/_generated/part";

/// A file of the sample, a text in it, and what is there instead.
type Change<'a> = (&'a str, &'a str, &'a str);

/// A repository of the sample that is removed at the end.
struct Repository(PathBuf);

impl Repository {
    fn new(changes: &[Change<'_>]) -> Self {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("skylight-protocol-sample-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(name);
        copy(
            &Path::new(SAMPLE).join("definitions"),
            &root.join("definitions"),
        );
        copy(
            &Path::new(SAMPLE).join("made-up.tsv"),
            &root.join("made-up.tsv"),
        );
        copy(
            &Path::new(SAMPLE).join("generate.toml"),
            &root.join(SETTINGS),
        );
        for name in ["group", "connection"] {
            let manifest = format!(
                "[package]\nname = \"sugarplum-skylight-protocol-{name}\"\n[dependencies]\nsugarplum-models = {{}}\neuclid = {{}}\n"
            );
            let folder = root.join("crates/skylight-protocol").join(name);
            fs::create_dir_all(&folder).expect("a folder");
            fs::write(folder.join("Cargo.toml"), manifest).expect("written");
        }
        for (file, old, new) in changes {
            let path = root.join(file);
            let text = fs::read_to_string(&path).expect("a file of the sample");
            assert!(text.contains(old), "{file} has no {old}");
            fs::write(path, text.replacen(old, new, 1)).expect("written");
        }
        Self(root)
    }

    fn generate(&self) -> Result<Generated, Vec<Problem>> {
        generate(&self.0, &self.0.join("definitions"))
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        // A folder that is left over in the folder for temporary files does no harm.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        for entry in from.read_dir().expect("a folder of the sample") {
            let entry = entry.expect("an entry");
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    } else {
        fs::create_dir_all(to.parent().expect("a folder")).expect("a folder");
        fs::copy(from, to).expect("copied");
    }
}

/// What is generated from the sample with these changes.
fn generated(changes: &[Change<'_>]) -> Generated {
    let generated = Repository::new(changes).generate();
    generated.unwrap_or_else(|problems| panic!("{changes:?}: {}", all(&problems)))
}

/// One file of it.
fn file(changes: &[Change<'_>], path: &str) -> String {
    let mut files = generated(changes).files;
    files.remove(path).unwrap_or_else(|| panic!("no {path}"))
}

fn all(problems: &[Problem]) -> String {
    let lines: Vec<_> = problems.iter().map(ToString::to_string).collect();
    lines.join("\n")
}

/// Fails unless generating with a change says this. What is left over counts too.
fn assert_problem(change: Change<'_>, wanted: &str) {
    let told = match Repository::new(&[change]).generate() {
        Ok(generated) => all(&generated.left_over),
        Err(problems) => all(&problems),
    };
    assert!(
        told.contains(wanted),
        "{change:?} says {told:?}, not {wanted:?}"
    );
}

#[test]
fn everything_is_written_as_expected() {
    let generated = generated(&[]);
    assert_eq!(all(&generated.left_over), "");
    let expected = Path::new(SAMPLE).join("expected");
    for (path, text) in &generated.files {
        let wanted = fs::read_to_string(expected.join(path.replace("/_generated", "")));
        let wanted = wanted.unwrap_or_else(|error| panic!("{path}: {error}"));
        assert_eq!(*text, wanted, "{path}");
    }
    assert_eq!(generated.files.len(), 15);
}

#[test]
fn all_inputs_are_told() {
    let repository = Repository::new(&[]);
    let inputs = repository.generate().expect("the sample is fine").inputs;
    for path in [
        SETTINGS,
        "crates/skylight-protocol/group/Cargo.toml",
        "definitions",
        "definitions/routines/things/GetThing.sky",
        "definitions/vectors/GetThing.toml",
        "definitions/recordings.toml",
        "made-up.tsv",
    ] {
        assert!(
            inputs.contains(&repository.0.join(path)),
            "{path} of {inputs:?}"
        );
    }
}
