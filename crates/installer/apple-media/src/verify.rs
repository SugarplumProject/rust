//! Comparing files with what a release has.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{Difference, Error, Mismatch, Property, Result};
use crate::extract::{Extracted, Options, Phase, Progress};
use crate::path::RelativePath;
use crate::release::{Pin, Release, Tree};
use crate::tree::{Folder, Hash, Node};

/// Where a dyld shared cache has its UUID.
const CACHE_UUID_OFFSET: u64 = 88;

/// How much is read at once.
const BUFFER: usize = 1 << 20;

/// Something in a tree on the disk.
struct Item {
    /// The index of its tree in the release.
    tree: usize,
    path: RelativePath,
    /// Where it is.
    on_disk: PathBuf,
    kind: Kind,
}

enum Kind {
    Folder,
    File { size: u64, executable: bool },
    Link { target: String },
}

/// Compares a folder that [`extract()`](crate::extract()) wrote, or that is laid out like that, with a release. It reads every file and
/// changes nothing.
///
/// Nothing in the folder is relied on. The hashes and signatures are made anew from the files, and the `.sig` files have to say the same.
/// What the release has no pin for may not be there, because nothing says what it has to be. The extras are compared if the options want
/// them or if the folder has them. Of the modes, only whether a file can be run counts, and owners do not.
///
/// It follows no link in the folder. Nobody else may be able to change the folder meanwhile, or this says nothing about it.
///
/// # Errors
///
/// - [`Error::Mismatch`] with every part that is wrong.
/// - [`Error::ReadBack`] if something could not be read.
/// - [`Error::Cancelled`] if the caller asked for it.
pub fn verify(release: &Release<'_>, folder: &Path, options: &Options<'_>) -> Result<Extracted> {
    fn hash_file(
        path: &Path,
        buffer: &mut [u8],
        progress: &mut impl FnMut(u64) -> Result<()>,
    ) -> Result<(Hash, u64)> {
        let mut file = File::open(path).map_err(read_error(path))?;
        let mut hasher = Sha256::new();
        let mut size = 0;
        loop {
            let len = match file.read(buffer) {
                Ok(0) => return Ok((Hash::finish(hasher), size)),
                Ok(len) => len,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(read_error(path)(error)),
            };
            hasher.update(&buffer[..len]);
            size += len as u64;
            progress(len as u64)?;
        }
    }

    /// What a `.sig` file has, or `None` if there is no file or it is no text. A longer one is cut, and so no signature.
    fn read_signature(path: &Path) -> Result<Option<String>> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_file() => {}
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(read_error(path)(error));
            }
            _ => return Ok(None),
        }
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(66).read_to_end(&mut bytes))
            .map_err(read_error(path))?;
        Ok(String::from_utf8(bytes).ok())
    }

    let there = |name: &str| fs::symlink_metadata(folder.join(name)).is_ok();
    let extras = options.extras
        || release
            .trees
            .iter()
            .any(|tree| tree.extra && there(tree.name));

    let mut wrong = Vec::new();
    let mut items = Vec::new();
    let mut present = Vec::new();
    for (index, tree) in release.trees(extras) {
        let path = folder.join(tree.name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() => {
                present.push((index, tree));
                list(tree, index, &path, "", &mut items, &mut wrong)?;
            }
            Ok(_) => wrong.push(mismatch(tree.name, Difference::OtherKind(Property::Folder))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                wrong.push(mismatch(tree.name, Difference::Missing(Property::Folder)));
            }
            Err(error) => return Err(read_error(&path)(error)),
        }
    }
    if folder.is_dir() {
        for name in names(folder)? {
            let known = release.trees(extras).any(|(_, tree)| {
                name == tree.name || tree.signature_file && name == signature_file(tree)
            });
            if !known {
                wrong.push(mismatch(name, Difference::Extra));
            }
        }
    }

    let total = items.iter().map(Item::size).fold(0, u64::saturating_add);
    let mut trees = vec![Folder::default(); release.trees.len()];
    let mut read = Extracted::default();
    let mut buffer = vec![0; BUFFER];
    for item in items {
        let node = match item.kind {
            Kind::Folder => Node::Folder(Folder::default()),
            Kind::Link { target } => Node::Link { target },
            Kind::File { executable, .. } => {
                let (hash, size) = hash_file(&item.on_disk, &mut buffer, &mut |bytes| {
                    options.check_cancelled()?;
                    read.bytes += bytes;
                    if let Some(report) = options.progress {
                        report(Progress {
                            phase: Phase::Checking,
                            done: read.bytes,
                            total,
                        });
                    }
                    Ok(())
                })?;
                read.files += 1;
                Node::File {
                    hash,
                    size,
                    executable,
                }
            }
        };
        // Each folder comes before what is in it, and a disk has no name twice.
        let _ = trees[item.tree].insert(&item.path, node);
    }

    for (index, tree) in present {
        wrong.extend(mismatches(tree, &trees[index], folder));
        if tree.signature_file {
            let name = signature_file(tree);
            let expected = trees[index].signature().to_string();
            let found = read_signature(&folder.join(&name))?;
            if found.as_deref() != Some(&format!("{expected}\n")) {
                wrong.push(mismatch(name, Difference::OtherSignature));
            }
        }
    }
    if wrong.is_empty() {
        Ok(read)
    } else {
        Err(Error::Mismatch(wrong))
    }
}

impl Item {
    const fn size(&self) -> u64 {
        match self.kind {
            Kind::File { size, .. } => size,
            Kind::Folder | Kind::Link { .. } => 0,
        }
    }
}

fn mismatch(path: impl Into<String>, difference: Difference) -> Mismatch {
    Mismatch {
        path: path.into(),
        difference,
    }
}

fn read_error(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    |source| Error::ReadBack { path, source }
}

fn signature_file(tree: &Tree<'_>) -> String {
    format!("{}.sig", tree.name)
}

/// The names in a folder, in order. One that is not UTF-8 has replacement characters, and is no name in any release.
fn names(folder: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(read_error(folder))? {
        let name = entry.map_err(read_error(folder))?.file_name();
        names.push(name.to_string_lossy().into_owned());
    }
    names.sort_unstable();
    Ok(names)
}

/// Adds everything in a folder of a tree that has a pin, each folder before what it has, and says what has none.
fn list(
    tree: &Tree<'_>,
    index: usize,
    folder: &Path,
    prefix: &str,
    items: &mut Vec<Item>,
    wrong: &mut Vec<Mismatch>,
) -> Result<()> {
    for name in names(folder)? {
        let path = format!("{prefix}{name}");
        let shown = || format!("{}/{}", tree.name, path.escape_debug());
        let Some(relative) = RelativePath::new(&path).filter(|_| tree.pins_path(&path)) else {
            wrong.push(mismatch(shown(), Difference::Extra));
            continue;
        };
        let on_disk = folder.join(&name);
        let metadata = fs::symlink_metadata(&on_disk).map_err(read_error(&on_disk))?;
        let kind = if metadata.is_dir() {
            Kind::Folder
        } else if metadata.is_file() {
            Kind::File {
                size: metadata.len(),
                executable: metadata.permissions().mode() & 0o100 != 0,
            }
        } else if metadata.is_symlink() {
            let target = fs::read_link(&on_disk).map_err(read_error(&on_disk))?;
            Kind::Link {
                target: target.to_string_lossy().into_owned(),
            }
        } else {
            // Opening a pipe would wait for its other end.
            wrong.push(mismatch(shown(), Difference::OtherKind(Property::File)));
            continue;
        };
        let is_folder = matches!(kind, Kind::Folder);
        items.push(Item {
            tree: index,
            path: relative,
            on_disk: on_disk.clone(),
            kind,
        });
        if is_folder {
            list(tree, index, &on_disk, &format!("{path}/"), items, wrong)?;
        }
    }
    Ok(())
}

/// What of a tree is not as its pins say. `folder` is where the tree is, for the header of a shared cache.
pub(crate) fn mismatches(tree: &Tree<'_>, contents: &Folder, folder: &Path) -> Vec<Mismatch> {
    /// The UUID in the header of a dyld shared cache, or `None` if the file is too short.
    fn cache_uuid(path: &Path) -> Option<Uuid> {
        let mut uuid = [0; 16];
        File::open(path)
            .ok()?
            .read_exact_at(&mut uuid, CACHE_UUID_OFFSET)
            .ok()?;
        Some(Uuid::from_bytes(uuid))
    }

    let mut mismatches = Vec::new();
    let mut compare = |path: String, expected: Property, found: Option<Property>| match found {
        None => mismatches.push(mismatch(path, Difference::Missing(expected))),
        Some(found) if found != expected => {
            mismatches.push(mismatch(path, Difference::Changed { expected, found }));
        }
        Some(_) => {}
    };
    let at = |path: &str| format!("{}/{path}", tree.name);
    let node = |path: &str| RelativePath::new(path).and_then(|path| contents.get(&path));
    let file = |path: &str| match node(path) {
        Some(Node::File { hash, size, .. }) => Some((*hash, *size)),
        _ => None,
    };
    for pin in tree.pins {
        match *pin {
            Pin::Tree(signature) => {
                compare(
                    tree.name.to_owned(),
                    Property::Signature(signature),
                    Some(Property::Signature(contents.signature())),
                );
            }
            Pin::Folder(path, signature) => {
                let found = match node(path) {
                    Some(Node::Folder(inner)) => Some(Property::Signature(inner.signature())),
                    _ => None,
                };
                compare(at(path), Property::Signature(signature), found);
            }
            Pin::File(path, hash) => compare(
                at(path),
                Property::Hash(hash),
                file(path).map(|(hash, _)| Property::Hash(hash)),
            ),
            Pin::SharedCache {
                path,
                size,
                uuid,
                hash,
            } => {
                let found = file(path);
                compare(
                    at(path),
                    Property::Size(size),
                    found.map(|(_, size)| Property::Size(size)),
                );
                let found_uuid = found.and_then(|_| cache_uuid(&folder.join(at(path))));
                compare(
                    at(path),
                    Property::Uuid(uuid),
                    found_uuid.map(Property::Uuid),
                );
                compare(
                    at(path),
                    Property::Hash(hash),
                    found.map(|(hash, _)| Property::Hash(hash)),
                );
            }
        }
    }
    mismatches
}
