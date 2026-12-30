//! Comparing files that are there with a release.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use sha2::{Digest, Sha256};
use sugarplum_installer_apple_media::{
    Error, Extracted, Hash, Options, Pin, Progress, Tree, TreeSignature, extract, verify,
};

use super::{Scratch, TREES, open, release, whole_update};

/// The files of the made-up installer in `out`, and their trees with pins.
fn extracted(scratch: &Scratch, extras: bool) -> Vec<Tree<'static>> {
    let options = Options {
        extras,
        ..Options::default()
    };
    let out = scratch.out();
    extract(
        &open(whole_update()).unwrap(),
        &release(TREES),
        &out,
        &options,
    )
    .unwrap();
    let hash = |path: &str| {
        let digest = Sha256::digest(fs::read(out.join(path)).unwrap());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Hash::from_hex(&hex).unwrap()
    };
    let signature = fs::read_to_string(out.join("things.sig")).unwrap();
    let signature = TreeSignature(Hash::from_hex(signature.trim_end()).unwrap());
    let more = if extras {
        vec![Pin::File("deep/er", hash("more/deep/er"))]
    } else {
        Vec::new()
    };
    let pins = [
        vec![Pin::Tree(signature)],
        vec![
            Pin::File("tool", hash("tools/tool")),
            Pin::File("notes", hash("tools/notes")),
        ],
        more,
    ];
    TREES
        .iter()
        .zip(pins)
        .map(|(tree, pins)| Tree {
            pins: pins.leak(),
            ..tree.clone()
        })
        .collect()
}

/// What is wrong, by its path.
fn wrong(trees: &[Tree<'_>], folder: &Path) -> Vec<String> {
    match verify(&release(trees), folder, &Options::default()) {
        Ok(_) => Vec::new(),
        Err(Error::Mismatch(mismatches)) => {
            mismatches.into_iter().map(|wrong| wrong.path).collect()
        }
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn what_was_unpacked_is_right() {
    let scratch = Scratch::new("verify");
    let trees = extracted(&scratch, false);
    let before = scratch.list();
    let last = Mutex::new(None);
    let report = |progress: Progress| *last.lock().unwrap() = Some(progress);
    let options = Options {
        progress: Some(&report),
        ..Options::default()
    };
    let read = verify(&release(&trees), &scratch.out(), &options).unwrap();
    let bytes = 7 + 2567 + 1536 + 17;
    assert_eq!(read, Extracted { files: 5, bytes });
    let last = last.into_inner().unwrap().unwrap();
    assert_eq!((last.done, last.total), (bytes, bytes));
    assert_eq!(scratch.list(), before);
}

#[test]
fn each_part_that_is_wrong_is_named() {
    /// A name, what is changed in the folder, and the paths that are wrong then.
    type Change = (&'static str, fn(&Path), &'static [&'static str]);
    let changes: &[Change] = &[
        (
            "contents",
            |out| fs::write(out.join("things/Library/Things/a.txt"), "A thing").unwrap(),
            &["things", "things.sig"],
        ),
        (
            "contents-and-signature",
            |out| {
                fs::write(out.join("things/Library/Things/a.txt"), "A thing").unwrap();
                fs::write(out.join("things.sig"), format!("{}\n", "0".repeat(64))).unwrap();
            },
            &["things", "things.sig"],
        ),
        (
            "signature",
            |out| fs::write(out.join("things.sig"), format!("{}\n", "0".repeat(64))).unwrap(),
            &["things.sig"],
        ),
        (
            "no-signature",
            |out| fs::remove_file(out.join("things.sig")).unwrap(),
            &["things.sig"],
        ),
        (
            "signature-is-a-link",
            |out| {
                fs::rename(out.join("things.sig"), out.join("../things.sig")).unwrap();
                symlink("../things.sig", out.join("things.sig")).unwrap();
            },
            &["things.sig"],
        ),
        (
            "mode",
            |out| {
                let path = out.join("things/Library/Things/a.txt");
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            },
            &["things", "things.sig"],
        ),
        (
            "another-target",
            |out| {
                let link = out.join("things/Library/Things/b/link");
                fs::remove_file(&link).unwrap();
                symlink("/etc/passwd", link).unwrap();
            },
            &["things", "things.sig"],
        ),
        (
            "left-out-of-signatures",
            |out| fs::write(out.join("things/Library/.DS_Store"), "?").unwrap(),
            &["things/Library/.DS_Store"],
        ),
        (
            "more-in-a-tree",
            |out| fs::write(out.join("tools/toolbox"), "?").unwrap(),
            &["tools/toolbox"],
        ),
        (
            "more-beside-the-trees",
            |out| fs::create_dir(out.join("other")).unwrap(),
            &["other"],
        ),
        (
            "file-is-a-link",
            |out| {
                fs::rename(out.join("tools/tool"), out.join("../tool")).unwrap();
                symlink("../../tool", out.join("tools/tool")).unwrap();
            },
            &["tools/tool"],
        ),
        (
            "tree-is-a-link",
            |out| {
                fs::rename(out.join("tools"), out.join("../tools")).unwrap();
                symlink("../tools", out.join("tools")).unwrap();
            },
            &["tools"],
        ),
        (
            "a-socket",
            |out| {
                fs::remove_file(out.join("tools/notes")).unwrap();
                // Its path would be too long for a socket.
                let short = std::env::temp_dir().join(format!("verify-{}", std::process::id()));
                drop(std::os::unix::net::UnixListener::bind(&short).unwrap());
                fs::rename(short, out.join("tools/notes")).unwrap();
            },
            &["tools/notes", "tools/notes"],
        ),
        (
            "missing",
            |out| fs::remove_dir_all(out.join("tools")).unwrap(),
            &["tools"],
        ),
        (
            "all-missing",
            |out| fs::remove_dir_all(out).unwrap(),
            &["things", "tools"],
        ),
    ];
    for (name, change, expected) in changes {
        let scratch = Scratch::new(&format!("verify-{name}"));
        let trees = extracted(&scratch, false);
        change(&scratch.out());
        assert_eq!(wrong(&trees, &scratch.out()), *expected, "{name}");
    }
}

#[test]
fn extras_are_compared_if_they_are_there() {
    let scratch = Scratch::new("verify-extras");
    let trees = extracted(&scratch, true);
    let none: [&str; 0] = [];
    assert_eq!(wrong(&trees, &scratch.out()), none);
    fs::write(scratch.out().join("more/deep/er"), "less").unwrap();
    assert_eq!(wrong(&trees, &scratch.out()), ["more/deep/er"]);
}

#[test]
fn it_can_be_cancelled() {
    let scratch = Scratch::new("verify-cancel");
    let trees = extracted(&scratch, false);
    let options = Options {
        cancel: Some(&AtomicBool::new(true)),
        ..Options::default()
    };
    let result = verify(&release(&trees), &scratch.out(), &options);
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
}
