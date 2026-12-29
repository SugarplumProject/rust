//! Where the generated files go, and the checks that the crates include them and that Git has none of them.
//!
//! A file is called what it would be called in the repository: `crates/skylight-protocol/window/src/lists/requests/generated.rs`.
//! The build script of a crate has its files in `OUT_DIR` instead, without the crate and `src/`.

#[cfg(feature = "cli")]
mod included;

#[cfg(feature = "cli")]
pub use included::not_included;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Problem, TEXTS};

const RUST_FILE: &str = "generated.rs";

/// The crate of a file, and where the file is below the `OUT_DIR` of the crate.
fn in_crate(path: &str) -> (&str, &str) {
    if let Some((home, rest)) = path.split_once("/src/") {
        return (home, rest);
    }
    match path.find("/tests/") {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => ("", path),
    }
}

/// The files of one crate, by their place below its `OUT_DIR`. `home` is its folder in the repository.
#[must_use]
pub fn of_crate<'f>(files: &'f BTreeMap<String, String>, home: &str) -> BTreeMap<&'f str, &'f str> {
    let own = files.iter().filter_map(|(path, text)| {
        let (its_crate, place) = in_crate(path);
        (its_crate == home).then_some((place, text.as_str()))
    });
    own.collect()
}

/// Writes the files of one crate to its `OUT_DIR`, without those of an earlier build. Cargo keeps the folder, so one that is no
/// longer made would still be included.
///
/// # Errors
///
/// A file can't be written or removed.
pub fn write_to_out_dir(files: &BTreeMap<&str, &str>, out_dir: &Path) -> Result<(), Problem> {
    for path in files_below(out_dir)? {
        let is_text = path.extension().is_some_and(|extension| extension == "txt")
            && path.parent().is_some_and(|folder| folder.ends_with(TEXTS));
        if path.ends_with(RUST_FILE) || is_text {
            fs::remove_file(&path).map_err(|error| failed(&path, "remove", &error))?;
        }
    }
    write(files.iter().map(|(path, text)| (*path, *text)), out_dir)
}

/// Writes files below a folder.
///
/// # Errors
///
/// A file can't be written.
pub fn write<'f>(
    files: impl IntoIterator<Item = (&'f str, &'f str)>,
    folder: &Path,
) -> Result<(), Problem> {
    for (path, text) in files {
        let path = folder.join(path);
        let written = match path.parent() {
            Some(parent) => fs::create_dir_all(parent),
            None => Ok(()),
        };
        written
            .and_then(|()| fs::write(&path, text))
            .map_err(|error| failed(&path, "write", &error))?;
    }
    Ok(())
}

/// Every file below a folder, in no order.
fn files_below(folder: &Path) -> Result<Vec<PathBuf>, Problem> {
    let mut found = Vec::new();
    let mut waiting = vec![folder.to_owned()];
    while let Some(folder) = waiting.pop() {
        let entries = folder
            .read_dir()
            .map_err(|error| failed(&folder, "read", &error))?;
        for entry in entries {
            let entry = entry.map_err(|error| failed(&folder, "read", &error))?;
            let kind = entry.file_type();
            let kind = kind.map_err(|error| failed(&entry.path(), "read", &error))?;
            if kind.is_dir() {
                waiting.push(entry.path());
            } else {
                found.push(entry.path());
            }
        }
    }
    Ok(found)
}

fn failed(path: &Path, action: &str, error: &std::io::Error) -> Problem {
    Problem::of_path(path, format!("can't {action} this: {error}"))
}

/// The generated files that Git has, a line for each. One that is deleted and only not staged yet is fine.
///
/// # Errors
///
/// Git can't say it.
pub fn committed(root: &Path) -> Result<Vec<String>, Problem> {
    let git = |arguments: &[&str]| {
        let done = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(arguments)
            .output()
            .map_err(|error| Problem::new(format!("can't run git: {error}")))?;
        // `git grep` that finds nothing has the status 1.
        let is_done = matches!(done.status.code(), Some(0 | 1)) && done.stderr.is_empty();
        if !is_done {
            let told = String::from_utf8_lossy(&done.stderr);
            return Err(Problem::new(format!("git: {}", told.trim())));
        }
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    };
    // The files that only a build has, and those that say that something writes them.
    let named = git(&["ls-files", "--", "*generated.rs", "*generated/*.txt"])?;
    let marked = "^(//|#).*@generated";
    let marked = git(&["grep", "--cached", "-lE", marked, "--", "*.rs"])?;
    let paths: std::collections::BTreeSet<_> = named.lines().chain(marked.lines()).collect();
    let there = paths.into_iter().filter(|path| root.join(path).exists());
    let wrong = there.map(|path| {
        format!("{path}: a build writes the generated files, and Git should have none")
    });
    Ok(wrong.collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder for one test, which is empty at first.
    pub(crate) fn empty_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "skylight-protocol-generator-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    #[test]
    fn a_crate_has_its_own_files() {
        let paths = [
            "crates/a/src/generated/One.txt",
            "crates/a/src/part/generated.rs",
            "crates/a/tests/all/generated.rs",
            "crates/a-b/src/generated.rs",
        ];
        let files = paths.map(|path| (path.to_owned(), String::new()));
        let files = BTreeMap::from(files);
        let own = |home| of_crate(&files, home).into_keys().collect::<Vec<_>>();
        assert_eq!(
            own("crates/a"),
            [
                "generated/One.txt",
                "part/generated.rs",
                "tests/all/generated.rs"
            ]
        );
        assert_eq!(own("crates/a-b"), ["generated.rs"]);
    }

    #[test]
    fn files_of_an_earlier_build_are_removed() {
        let out = empty_folder("out");
        let old = [
            ("generated/Old.txt", ""),
            ("part/generated.rs", ""),
            ("kept.txt", ""),
        ];
        write(old, &out).expect("written");
        write_to_out_dir(&BTreeMap::from([("generated.rs", "new")]), &out).expect("written");
        let mut left = files_below(&out).expect("a folder");
        left.sort();
        assert_eq!(left, [out.join("generated.rs"), out.join("kept.txt")]);
        fs::remove_dir_all(out).expect("removed");
    }

    #[test]
    fn git_has_no_generated_file() {
        let root = empty_folder("git");
        let files = [
            ("src/generated.rs", ""),
            ("src/generated/One.txt", ""),
            ("src/table.rs", "// @generated by a tool.\n"),
            ("src/mine.rs", "\"@generated\""),
        ];
        write(files, &root).expect("written");
        for arguments in [["init", "-q"], ["add", "-A"]] {
            let done = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(arguments)
                .status();
            assert!(done.expect("git runs").success());
        }
        let found = committed(&root).expect("Git answers");
        let names: Vec<_> = found
            .iter()
            .filter_map(|line| line.split(':').next())
            .collect();
        assert_eq!(
            names,
            ["src/generated.rs", "src/generated/One.txt", "src/table.rs"]
        );
        fs::remove_file(root.join("src/generated.rs")).expect("removed");
        assert_eq!(committed(&root).expect("Git answers").len(), 2);
        fs::remove_dir_all(root).expect("removed");
    }
}
