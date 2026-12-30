//! Extracting from made-up installers, whole and broken ones.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use archive::{CHUNK, Item, chunk_header, payload, update, zip};
use disk::{Volume, apple_disk, guid_disk, image, image_of};
use sugarplum_installer_apple_media::{
    Difference, Error, Extracted, Hash, Installer, Layout, MacOsVersion, Options, Phase, Pin,
    Progress, Release, Rule, SoftwareUpdate, Tree, TreeSignature, extract,
};

mod archive;
mod disk;
mod verify;

/// A folder for the output of a test, which is removed when the test passes.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("apple-media-{test}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn out(&self) -> PathBuf {
        self.0.join("out")
    }

    /// Everything in the folder: `755/` for a folder, the target for a link, and the mode and the contents for a file.
    fn list(&self) -> BTreeMap<String, String> {
        fn add(folder: &Path, top: &Path, list: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let metadata = fs::symlink_metadata(&path).unwrap();
                let mode = metadata.permissions().mode() & 0o7777;
                let what = if metadata.is_symlink() {
                    format!("-> {}", fs::read_link(&path).unwrap().display())
                } else if metadata.is_dir() {
                    add(&path, top, list);
                    format!("{mode:o}/")
                } else {
                    let contents = fs::read(&path).unwrap();
                    let start = String::from_utf8_lossy(&contents[..contents.len().min(12)])
                        .escape_debug()
                        .to_string();
                    format!("{mode:o} {} {start}", contents.len())
                };
                list.insert(
                    path.strip_prefix(top).unwrap().to_str().unwrap().to_owned(),
                    what,
                );
            }
        }
        let mut list = BTreeMap::new();
        add(&self.0, &self.0, &mut list);
        list
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

const TREES: &[Tree<'static>] = &[
    Tree {
        name: "things",
        extra: false,
        signature_file: true,
        layout: Layout::AsOnMacOs,
        rules: &[Rule::Folder("Library/Things")],
        pins: &[],
    },
    Tree {
        name: "tools",
        extra: false,
        signature_file: false,
        layout: Layout::Flat,
        rules: &[Rule::Item("usr/bin/tool"), Rule::Item("usr/bin/notes")],
        pins: &[],
    },
    Tree {
        name: "more",
        extra: true,
        signature_file: false,
        layout: Layout::Below("Library/More"),
        rules: &[Rule::Folder("Library/More")],
        pins: &[],
    },
];

fn release<'a>(trees: &'a [Tree<'a>]) -> Release<'a> {
    Release {
        version: MacOsVersion {
            version: "11.0".into(),
            build: "1A1".into(),
        },
        trees,
    }
}

/// Bytes that do not get smaller, which are different for each seed.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 56) as u8
    };
    (0..len).map(|_| next()).collect()
}

/// The files of the made-up macOS, in several payloads.
fn payloads() -> Vec<Vec<u8>> {
    let folders = [
        "",
        "Library",
        "Library/Things",
        "Library/Things/empty",
        "usr",
        "usr/bin",
    ];
    vec![
        payload(&folders.map(Item::folder)),
        payload(&[
            Item::file("Library/Things/a.txt", "a thing").blob(*b"XAT", 5, b"attrs"),
            Item::link("Library/Things/b/link", "../a.txt"),
            Item::file("Library/Things/b/zeros", vec![0; 3 * CHUNK]),
            Item::file("Library/Unwanted", noise(2 * CHUNK, 1)),
            Item::file("Library/Things/b/noise", noise(5 * CHUNK + 7, 2)),
        ]),
        payload(&[
            Item::file("Library/More/deep/er", "more"),
            Item::file("usr/bin/tool", b"\xcf\xfa\xed\xfe and the rest"),
            Item::file("usr/bin/notes", ""),
            // Nobody wants these, so they do not matter.
            Item::new(b'P', "usr/pipe"),
            Item::link("usr/away", "/private/var"),
        ]),
    ]
}

fn whole_update() -> Vec<u8> {
    update("11.0", "1A1", &payloads())
}

/// The disk image with an update.
fn shared_support(update: &[u8], before: &[u8]) -> Vec<u8> {
    let firmware = zip(&[("Info.plist".to_owned(), b"for something else".to_vec())]);
    let volume = Volume::scattered(&[
        ("com_apple_MobileAsset_MacSoftwareUpdate/1.zip", &firmware),
        ("com_apple_MobileAsset_MacSoftwareUpdate/2.zip", update),
        ("com_apple_MobileAsset_MacSoftwareUpdate/2.xml", b"<plist/>"),
        (
            "com_apple_MobileAsset_SFRSoftwareUpdate/3.zip",
            b"not even a zip file",
        ),
    ]);
    image(&guid_disk(&volume.build().bytes), before)
}

/// The volume that `createinstallmedia` makes.
fn media(shared_support: &[u8]) -> Vec<u8> {
    let volume = Volume::scattered(&[
        (".IABootFiles/kernelcache", b"boot"),
        ("Applications/Utilities/readme", b"no installer"),
        ("Install macOS Made Up.app/Contents/Info.plist", b"<plist/>"),
        (
            "Install macOS Made Up.app/Contents/SharedSupport/SharedSupport.dmg",
            shared_support,
        ),
    ]);
    volume.build().bytes
}

fn open(bytes: Vec<u8>) -> Result<Installer, Error> {
    Installer::from_source(Arc::new(bytes))
}

/// The error of an installer whose only payload has these bytes, after it was made sure that nothing is left of it.
fn broken(test: &str, payload: Vec<u8>) -> String {
    let scratch = Scratch::new(test);
    let installer = open(update("11.0", "1A1", &[payload])).unwrap();
    let error = extract(
        &installer,
        &release(TREES),
        &scratch.out(),
        &Options::default(),
    )
    .unwrap_err();
    // The installer can be read, so it is never an I/O error.
    assert!(!matches!(error, Error::Bug(_) | Error::Read(_)), "{error}");
    assert!(scratch.list().is_empty(), "{:?}", scratch.list());
    error.to_string()
}

#[test]
fn every_kind_of_installer_has_the_same_files() {
    let update = whole_update();
    let dmg = shared_support(&update, b"");
    let package = shared_support(&update, b"xar! and what else is in a package");
    let media = media(&package);
    for (kind, installer) in [
        ("update", update),
        ("dmg", dmg),
        ("package", package),
        ("apple-disk", apple_disk(&media)),
        ("guid-disk", guid_disk(&media)),
        ("volume", media),
    ] {
        let scratch = Scratch::new(kind);
        let installer = open(installer).unwrap();
        assert_eq!(installer.version().to_string(), "11.0 (1A1)");
        let extracted = extract(
            &installer,
            &release(TREES),
            &scratch.out(),
            &Options::default(),
        )
        .unwrap();
        let noise = String::from_utf8_lossy(&noise(12, 2))
            .escape_debug()
            .to_string();
        let expected = [
            ("out", "755/"),
            ("out/things", "755/"),
            // As harness/tools/tree-sig.py has it for the same files.
            ("out/things.sig", "644 65 c3207552e8db"),
            ("out/things/Library", "755/"),
            ("out/things/Library/Things", "755/"),
            ("out/things/Library/Things/a.txt", "644 7 a thing"),
            ("out/things/Library/Things/b", "755/"),
            ("out/things/Library/Things/b/link", "-> ../a.txt"),
            (
                "out/things/Library/Things/b/noise",
                &format!("644 2567 {noise}"),
            ),
            (
                "out/things/Library/Things/b/zeros",
                &format!("644 1536 {}", "\\0".repeat(12)),
            ),
            ("out/tools", "755/"),
            ("out/tools/notes", "644 0 "),
            (
                "out/tools/tool",
                "755 17 \u{fffd}\u{fffd}\u{fffd}\u{fffd} and the",
            ),
        ];
        let expected = expected.map(|(path, what)| (path.to_owned(), what.to_owned()));
        assert_eq!(scratch.list(), BTreeMap::from(expected), "{kind}");
        assert_eq!(
            extracted,
            Extracted {
                files: 5,
                bytes: 7 + 2567 + 1536 + 17
            }
        );
    }
}

#[test]
fn extras_are_written_if_they_are_wanted() {
    let scratch = Scratch::new("extras");
    let options = Options {
        extras: true,
        ..Options::default()
    };
    extract(
        &open(whole_update()).unwrap(),
        &release(TREES),
        &scratch.out(),
        &options,
    )
    .unwrap();
    assert_eq!(scratch.list()["out/more/deep/er"], "644 4 more");
}

#[test]
fn progress_goes_to_the_end() {
    let scratch = Scratch::new("progress");
    let reports = Mutex::new(Vec::new());
    let report = |progress: Progress| reports.lock().unwrap().push(progress);
    let options = Options {
        progress: Some(&report),
        ..Options::default()
    };
    extract(
        &open(whole_update()).unwrap(),
        &release(TREES),
        &scratch.out(),
        &options,
    )
    .unwrap();
    let total = payloads().iter().map(|payload| payload.len() as u64).sum();
    let mut reports = reports.into_inner().unwrap();
    let checking = Progress {
        phase: Phase::Checking,
        done: total,
        total,
    };
    assert_eq!(reports.pop(), Some(checking));
    let last = reports.iter().map(|progress| progress.done).max();
    assert_eq!(last, Some(total));
    assert!(
        reports
            .iter()
            .all(|progress| progress.phase == Phase::Unpacking && progress.total == total)
    );
}

#[test]
fn it_can_be_cancelled_at_any_time() {
    let installer = open(whole_update()).unwrap();
    let steps = AtomicU64::new(0);
    let count = |_: Progress| {
        steps.fetch_add(1, Ordering::Relaxed);
    };
    let scratch = Scratch::new("cancel");
    let options = Options {
        progress: Some(&count),
        ..Options::default()
    };
    extract(
        &installer,
        &release(TREES),
        &scratch.0.join("whole"),
        &options,
    )
    .unwrap();
    fs::remove_dir_all(scratch.0.join("whole")).unwrap();
    for stop in 0..steps.into_inner() {
        let cancel = AtomicBool::new(stop == 0);
        let left = AtomicU64::new(stop);
        let report = |_: Progress| {
            if left.fetch_sub(1, Ordering::Relaxed) == 1 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let options = Options {
            progress: Some(&report),
            cancel: Some(&cancel),
            ..Options::default()
        };
        let result = extract(&installer, &release(TREES), &scratch.out(), &options);
        assert!(
            matches!(result, Err(Error::Cancelled)),
            "{result:?} after {stop}"
        );
        assert!(scratch.list().is_empty());
    }
}

#[test]
fn nothing_is_written_over() {
    let installer = open(whole_update()).unwrap();
    for name in ["out", "out.partial"] {
        let scratch = Scratch::new(name);
        fs::create_dir(scratch.0.join(name)).unwrap();
        fs::write(scratch.0.join(name).join("mine"), "keep").unwrap();
        let before = scratch.list();
        let result = extract(
            &installer,
            &release(TREES),
            &scratch.out(),
            &Options::default(),
        );
        let Err(Error::OutputExists(path)) = result else {
            panic!("{result:?}");
        };
        assert_eq!(path, scratch.0.join(name));
        assert_eq!(scratch.list(), before);
    }
}

#[test]
fn another_macos_is_refused() {
    let scratch = Scratch::new("version");
    let installer = open(update("12.0", "2A1", &payloads())).unwrap();
    let error = extract(
        &installer,
        &release(TREES),
        &scratch.out(),
        &Options::default(),
    )
    .unwrap_err();
    assert!(matches!(error, Error::WrongRelease { .. }));
    assert!(
        error.to_string().contains("12.0 (2A1)") && error.to_string().contains("11.0 (1A1)"),
        "{error}"
    );
}

#[test]
fn all_that_is_missing_is_named() {
    let scratch = Scratch::new("missing");
    let mut payloads = payloads();
    payloads.truncate(1);
    let installer = open(update("11.0", "1A1", &payloads)).unwrap();
    let result = extract(
        &installer,
        &release(TREES),
        &scratch.out(),
        &Options::default(),
    );
    let Err(Error::Missing(missing)) = result else {
        panic!("{result:?}");
    };
    assert_eq!(
        missing,
        ["Library/Things/…", "usr/bin/tool", "usr/bin/notes"]
    );
    assert!(scratch.list().is_empty());
}

#[test]
fn all_that_is_different_is_named() {
    const WRONG: Hash =
        Hash::from_hex("00000000000000000000000000000000000000000000000000000000000000ff").unwrap();
    // `shasum -a 256` of an empty file.
    const EMPTY: Hash =
        Hash::from_hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855").unwrap();
    const SIGNATURE: TreeSignature = TreeSignature(WRONG);
    let cache = Pin::SharedCache {
        path: "tool",
        size: 17,
        uuid: uuid::Uuid::nil(),
        hash: WRONG,
    };
    let things = Tree {
        pins: &[
            Pin::Tree(SIGNATURE),
            Pin::Folder("Library/Things/b", SIGNATURE),
            Pin::Folder("Library/Things/a.txt", SIGNATURE),
            Pin::File("Library/Things/c", WRONG),
        ],
        ..TREES[0].clone()
    };
    let pins = [Pin::File("notes", EMPTY), Pin::File("tool", WRONG), cache];
    let tools = Tree {
        pins: &pins,
        ..TREES[1].clone()
    };
    let scratch = Scratch::new("different");
    let result = extract(
        &open(whole_update()).unwrap(),
        &release(&[things, tools]),
        &scratch.out(),
        &Options::default(),
    );
    let Err(Error::Mismatch(mismatches)) = result else {
        panic!("{result:?}");
    };
    let found: Vec<_> = mismatches
        .iter()
        .map(|mismatch| {
            (
                &*mismatch.path,
                matches!(mismatch.difference, Difference::Missing(_)),
            )
        })
        .collect();
    let expected = [
        ("things", false),
        ("things/Library/Things/b", false),
        ("things/Library/Things/a.txt", true),
        ("things/Library/Things/c", true),
        ("tools/tool", false),
        // It is too short for a UUID.
        ("tools/tool", true),
        ("tools/tool", false),
    ];
    assert_eq!(found, expected);
    assert!(scratch.list().is_empty());
}

#[test]
fn a_path_can_not_leave_the_folder() {
    for path in [
        "../evil",
        "Library/Things/../../../evil",
        "/Library/Things/evil",
        "Library/Things//evil",
        "Library/Things/./evil",
    ] {
        let error = broken("path", payload(&[Item::file(path, "evil")]));
        assert!(error.contains(path), "{error}");
        // Not even one that nobody wants, or of a folder.
        broken("path", payload(&[Item::folder(&format!("usr/../{path}"))]));
    }
    broken(
        "path",
        payload(&[Item::file("Library/Things/nul\0", "evil")]),
    );
    broken(
        "path",
        payload(&[Item::new(b'F', b"Library/Things/\xff").blob(*b"DAT", 0, b"")]),
    );
    broken("path", payload(&[Item::file("", "evil")]));
    broken(
        "path",
        payload(&[Item::file(
            &format!("Library/Things/{}", "long/".repeat(1000)),
            "evil",
        )]),
    );
}

#[test]
fn a_link_can_not_leave_the_folder() {
    for target in [
        "/etc/passwd",
        "../../../evil",
        "b/../../../../evil",
        "",
        "nul\0",
    ] {
        broken(
            "link",
            payload(&[Item::link("Library/Things/link", target)]),
        );
    }
    broken("link", payload(&[Item::new(b'L', "Library/Things/link")]));
    broken(
        "link",
        payload(&[Item::link("Library/Things/link", b"\xff")]),
    );
}

#[test]
fn nothing_is_there_twice() {
    let file = || Item::file("Library/Things/a", "one");
    for other in [
        file(),
        Item::link("Library/Things/a", "b"),
        Item::file("Library/Things/a/b", "below a file"),
    ] {
        broken("twice", payload(&[file(), other.clone()]));
        broken("twice", payload(&[other, file()]));
    }
    // A link is no folder for what comes after it.
    let link = Item::link("Library/Things/link", "b");
    broken(
        "twice",
        payload(&[link, Item::file("Library/Things/link/file", "evil")]),
    );
}

#[test]
fn what_is_wanted_has_to_be_a_file_or_a_link() {
    let error = broken("kind", payload(&[Item::new(b'P', "Library/Things/pipe")]));
    assert!(error.contains("Library/Things/pipe"), "{error}");
    broken(
        "kind",
        payload(&[Item::new(b'F', "Library/Things/no-contents")]),
    );
}

#[test]
fn lengths_are_not_trusted() {
    let entry = |key, len| payload(&[Item::new(b'F', "Library/Things/a").blob(key, len, b"few")]);
    for len in [4, u64::from(u32::MAX), u64::MAX] {
        broken("length", entry(*b"DAT", len));
        broken("length", entry(*b"XAT", len));
    }
    let chunk = |size: u64, header: Vec<u8>, bytes: &[u8]| {
        [b"pbzx".as_slice(), &size.to_be_bytes(), &header, bytes].concat()
    };
    let size = CHUNK as u64;
    broken("length", chunk(u64::MAX, chunk_header(4, 4), b"YAA1"));
    for (unpacked, packed) in [
        (0, 0),
        (size, 0),
        (0, size),
        (size + 1, 4),
        (4, 5),
        (size, size),
        (u64::MAX, 4),
        (u64::MAX, u64::MAX),
    ] {
        broken(
            "length",
            chunk(size, chunk_header(unpacked, packed), b"YAA1"),
        );
    }
}

#[test]
fn a_payload_can_not_be_cut_off() {
    let whole = payloads().remove(1);
    let (mut errors, mut tries) = (0, 0);
    for len in (0..whole.len()).step_by(11) {
        tries += 1;
        let scratch = Scratch::new("cut-off");
        let installer = open(update("11.0", "1A1", &[whole[..len].to_vec()])).unwrap();
        let error = extract(
            &installer,
            &release(TREES),
            &scratch.out(),
            &Options::default(),
        )
        .unwrap_err();
        // The other payloads are missing. That is all that is wrong if it ends after a whole entry.
        errors += usize::from(!matches!(error, Error::Missing(_)));
        assert!(!matches!(error, Error::Bug(_)), "{error}");
    }
    assert!(errors > tries - 8, "{errors} of {tries}");
}

#[test]
fn what_is_no_installer_is_refused() {
    let text = b"This is a text file. ".repeat(200);
    let volume = Volume::new(&[("readme", b"nothing here")]).build().bytes;
    let no_payloads = zip(&[("Info.plist".to_owned(), Vec::new())]);
    let empty = guid_disk(&volume);
    let empty_media = apple_disk(&volume);
    for bytes in [
        Vec::new(),
        b"PK".to_vec(),
        text,
        noise(5000, 3),
        volume,
        no_payloads,
        image(&empty, b""),
        empty_media,
    ] {
        let error = open(bytes).err().unwrap();
        assert!(matches!(error, Error::NotAnInstaller(_)), "{error:?}");
    }
}

#[test]
fn a_file_that_is_not_there_is_an_error() {
    assert!(matches!(
        Installer::open(Path::new("/nowhere/installer.iso")),
        Err(Error::Read(_))
    ));
    assert!(matches!(
        Installer::open(Path::new("/")),
        Err(Error::Read(_))
    ));
}

#[test]
fn a_disk_image_that_can_not_be_read_is_an_error() {
    let zlib = image_of(&[(0x8000_0005, 0, 8, 0, 10)], &[1; 10], b"");
    let error = open(zlib).err().unwrap();
    assert!(matches!(error, Error::Unsupported { .. }), "{error}");
    for chunk in [
        (1, 0, 1, 0, 100),
        (1, 0, 1, 1 << 40, 512),
        (1, 0, usize::MAX, 0, 512),
        (1, usize::MAX, 1, 0, 512),
        (0, 0, 1 << 50, 0, 0),
        (1, usize::MAX / 512, 1, usize::MAX, 512),
    ] {
        let error = open(image_of(&[chunk], &[1; 512], b"")).err().unwrap();
        assert!(matches!(error, Error::Damaged { .. }), "{chunk:?}: {error}");
    }
    let twice = image_of(&[(1, 0, 2, 0, 1024), (1, 1, 1, 0, 512)], &[1; 1024], b"");
    assert!(matches!(open(twice), Err(Error::Damaged { .. })));
}

/// Writes something else over bytes of an installer, and then opens it.
fn patched(bytes: &[u8], at: usize, patch: &[u8]) -> Result<Installer, Error> {
    let mut bytes = bytes.to_vec();
    bytes[at..][..patch.len()].copy_from_slice(patch);
    open(bytes)
}

#[test]
fn a_tree_that_goes_in_circles_is_an_error() {
    const NODE: usize = 2048;
    let names: Vec<_> = (0..60)
        .map(|index| format!("folder {index}/file"))
        .collect();
    let files: Vec<_> = names
        .iter()
        .map(|name| (&**name, b"x".as_slice()))
        .collect();
    let volume = Volume::new(&files).build();
    let catalog = volume.catalog;
    let root = u32::from_be_bytes(volume.bytes[catalog + 16..][..4].try_into().unwrap());
    assert!(root > 3, "the tree has only {root} nodes");
    assert!(matches!(
        open(volume.bytes.clone()),
        Err(Error::NotAnInstaller(_))
    ));
    // Leaves that follow each other in a circle.
    for leaf in 1..root {
        for next in [leaf, 1, root, u32::MAX] {
            let result = patched(
                &volume.bytes,
                catalog + leaf as usize * NODE,
                &next.to_be_bytes(),
            );
            assert!(!matches!(result, Err(Error::Bug(_)) | Ok(_)));
        }
    }
    let first = patched(&volume.bytes, catalog + NODE, &1_u32.to_be_bytes());
    assert!(matches!(first, Err(Error::Damaged { .. })));
    // A root that is below itself. The number of its first node is behind the key.
    let record = catalog + root as usize * NODE + 14;
    let key = usize::from(u16::from_be_bytes([
        volume.bytes[record],
        volume.bytes[record + 1],
    ]));
    let result = patched(&volume.bytes, record + 2 + key, &root.to_be_bytes());
    assert!(matches!(result, Err(Error::Damaged { .. })));
}

#[test]
fn a_file_that_lacks_blocks_is_an_error() {
    let update = whole_update();
    let volume =
        Volume::scattered(&[("com_apple_MobileAsset_MacSoftwareUpdate/1.zip", &update)]).build();
    assert!(open(volume.bytes.clone()).is_ok());
    // The first record of the overflow file has the blocks after the first eight of the file.
    let record = volume.overflow + 2048 + 14;
    let runs = record + 12;
    for patch in [[0; 64], [0xff; 64]] {
        assert!(matches!(
            patched(&volume.bytes, runs, &patch),
            Err(Error::Damaged { .. })
        ));
    }
    // It is for another file.
    assert!(matches!(
        patched(&volume.bytes, record + 4, &[0; 4]),
        Err(Error::Damaged { .. })
    ));
}

/// What happens with an installer that has something wrong. It has to be an error that says what, or still work.
fn try_to_extract(scratch: &Scratch, bytes: Vec<u8>) -> Option<Error> {
    let _ = fs::remove_dir_all(scratch.out());
    let result = open(bytes).and_then(|installer| {
        extract(
            &installer,
            &release(TREES),
            &scratch.out(),
            &Options::default(),
        )
    });
    if let Err(error) = &result {
        assert!(!matches!(error, Error::Read(_)), "{error}");
        assert!(scratch.list().is_empty());
    }
    result.err()
}

#[test]
fn an_installer_can_not_be_cut_off() {
    let scratch = Scratch::new("truncated");
    let package = shared_support(&whole_update(), b"a package");
    let whole = apple_disk(&media(&package));
    for bytes in [&package, &whole, &whole_update()] {
        // What is behind the last block of the file does not matter.
        for len in (0..bytes.len() * 9 / 10).step_by(1 + bytes.len() / 200) {
            let error = try_to_extract(&scratch, bytes[..len].to_vec());
            assert!(
                !matches!(error, None | Some(Error::Bug(_))),
                "{len}: {error:?}"
            );
            // The end is right, but something in the middle is missing.
            let hole = [&bytes[..len], &bytes[len + bytes.len() / 10..]].concat();
            let error = try_to_extract(&scratch, hole);
            assert!(!matches!(error, Some(Error::Bug(_))), "{len}: {error:?}");
        }
    }
}

#[test]
fn a_damaged_installer_is_no_panic() {
    let scratch = Scratch::new("damaged");
    let package = shared_support(&whole_update(), b"a package");
    let whole = apple_disk(&media(&package));
    let places = noise(4 * 300, 4);
    let mut places = places
        .as_chunks()
        .0
        .iter()
        .map(|bytes| u32::from_le_bytes(*bytes) as usize);
    for (index, bytes) in [&package, &whole, &whole_update()]
        .into_iter()
        .cycle()
        .take(300)
        .enumerate()
    {
        let mut bytes = bytes.clone();
        let at = places.next().unwrap() % (bytes.len() - 8);
        match index % 4 {
            0 => bytes[at] ^= 1 << (index % 8),
            1 => bytes[at..at + 4].fill(0xff),
            2 => bytes[at..at + 8].fill(0),
            _ => bytes[at..at + 8].fill(0x7f),
        }
        let error = try_to_extract(&scratch, bytes);
        assert!(
            !matches!(error, Some(Error::Bug(_))),
            "{index} at {at}: {error:?}"
        );
    }
}
