//! Writing the files of a release.

use std::cmp::Reverse;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread;

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::macho::{change_dependency, is_mach_o};
use crate::path::RelativePath;
use crate::release::{Release, Wanted};
use crate::tree::{Folder, Hash, Node};
use crate::update::{Contents, Entry, EntryKind, SoftwareUpdate};
use crate::verify::mismatches;

const PART: &str = "the software update";

/// Each thread needs about 25 MiB, and more of them would mostly wait for the disk.
const MAX_THREADS: usize = 8;

/// The largest library that is changed, which is done in memory. The one of Big Sur has 100 KB.
const MAX_CHANGED_FILE: usize = 64 << 20;

/// How to [`extract()`] or [`verify()`](crate::verify()).
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    /// Also takes the trees that only the test harness needs.
    pub extras: bool,
    /// Is told how far it is, from several threads.
    pub progress: Option<&'a (dyn Fn(Progress) + Sync)>,
    /// Stops it once it is `true`, which ends it with [`Error::Cancelled`].
    pub cancel: Option<&'a AtomicBool>,
}

impl Options<'_> {
    pub(crate) fn check_cancelled(&self) -> Result<()> {
        if self
            .cancel
            .is_some_and(|cancel| cancel.load(Ordering::Relaxed))
        {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// What [`extract()`] is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Reading the installer and writing the files.
    Unpacking,
    /// Comparing them with the release.
    Checking,
}

/// How far [`extract()`] or [`verify()`](crate::verify()) is. Reports can come in the wrong order, because they come from several threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// What it is doing.
    pub phase: Phase,
    /// How many bytes are done: of the installer's payloads, or of the files that [`verify()`](crate::verify()) reads.
    pub done: u64,
    /// How many there are.
    pub total: u64,
}

/// What [`extract()`] wrote, or [`verify()`](crate::verify()) read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extracted {
    /// How many files, without links and `.sig` files.
    pub files: u64,
    /// How many bytes they have.
    pub bytes: u64,
}

/// A file or link that was found.
struct Found {
    /// The index of its tree in the release.
    tree: usize,
    path: RelativePath,
    node: Node,
}

/// Writes the files of a release into the new folder `out`, and checks that they are the ones that Apple shipped.
///
/// The folder only gets its name when everything in it is right. Until then it is `out` with `.partial` at the end, which is removed
/// if something fails. Folders and what can be run have the mode 0755, and other files 0644.
///
/// # Errors
///
/// - [`Error::WrongRelease`] if the installer is for another version of macOS. It is found out before anything is written.
/// - [`Error::OutputExists`] if `out` or the folder with `.partial` is there.
/// - [`Error::Missing`] and [`Error::Mismatch`] if the installer does not have the files that the release says.
/// - [`Error::Cancelled`] if the caller asked for it.
/// - Any other [`Error`] of reading the installer or of writing the files.
pub fn extract(
    update: &dyn SoftwareUpdate,
    release: &Release<'_>,
    out: &Path,
    options: &Options<'_>,
) -> Result<Extracted> {
    if *update.version() != release.version {
        return Err(Error::WrongRelease {
            found: update.version().clone(),
            needed: release.version.clone(),
        });
    }
    if fs::symlink_metadata(out).is_ok() {
        return Err(Error::OutputExists(out.to_owned()));
    }
    let staging = Staging::create(out)?;
    let sizes = update.payload_sizes();
    // The installer says these, so they can be anything.
    let total = sizes.iter().copied().fold(0, u64::saturating_add);
    let found = unpack(
        update,
        (&sizes, total),
        &release.wanted(options.extras),
        &staging.path,
        options,
    )?;
    if let Some(report) = options.progress {
        report(Progress {
            phase: Phase::Checking,
            done: total,
            total,
        });
    }

    let mut trees = vec![Folder::default(); release.trees.len()];
    let mut extracted = Extracted::default();
    for Found { tree, path, node } in found {
        if let Node::File { size, .. } = node {
            extracted.files += 1;
            extracted.bytes += size;
        }
        trees[tree]
            .insert(&path, node)
            .map_err(|_| twice(path.as_str()))?;
    }
    for (index, tree) in release.trees(options.extras) {
        finish_tree(&staging.path.join(tree.name), &trees[index])?;
    }
    let mut wrong = Vec::new();
    for (index, tree) in release.trees(options.extras) {
        wrong.extend(mismatches(tree, &trees[index], &staging.path));
    }
    if !wrong.is_empty() {
        return Err(Error::Mismatch(wrong));
    }
    for (index, tree) in release
        .trees(options.extras)
        .filter(|(_, tree)| tree.signature_file)
    {
        let path = staging.path.join(format!("{}.sig", tree.name));
        let text = format!("{}\n", trees[index].signature());
        create_file(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(write_error(&path))?;
    }
    options.check_cancelled()?;
    staging.finish(out)?;
    Ok(extracted)
}

/// The output folder until it is complete. It is removed if that does not happen.
struct Staging {
    path: PathBuf,
}

impl Staging {
    fn create(out: &Path) -> Result<Self> {
        let mut path = out.as_os_str().to_owned();
        path.push(".partial");
        let path = PathBuf::from(path);
        match fs::create_dir(&path) {
            Ok(()) => {}
            // It is not ours, so it stays.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(Error::OutputExists(path));
            }
            Err(error) => return Err(write_error(&path)(error)),
        }
        let staging = Self { path };
        fs::set_permissions(&staging.path, Permissions::from_mode(0o755))
            .map_err(write_error(&staging.path))?;
        Ok(staging)
    }

    fn finish(self, out: &Path) -> Result<()> {
        // Dropping it finds nothing to remove after that.
        fs::rename(&self.path, out).map_err(write_error(out))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // The error that led here is more useful than one of this.
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_error(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    |source| Error::Write { path, source }
}

fn twice(path: &str) -> Error {
    Error::damaged(PART, format!("it has something else at {path} too"))
}

/// A new file that others can read. It fails if something is there, also a link.
fn create_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(0o644))?;
    Ok(file)
}

/// Writes every file that is wanted, and says what was found. The links are left for later, so that no file is written through one.
fn unpack(
    update: &dyn SoftwareUpdate,
    (sizes, total): (&[u64], u64),
    wanted: &[Wanted<'_>],
    staging: &Path,
    options: &Options<'_>,
) -> Result<Vec<Found>> {
    /// Refuses a path that is not below the top folder, also if nobody wants it.
    fn check_path(entry: &Entry<'_>) -> Result<()> {
        let top = entry.path.is_empty() && entry.kind == EntryKind::Folder;
        if top || RelativePath::new(entry.path).is_some() {
            return Ok(());
        }
        Err(Error::damaged(
            PART,
            format!("it has the path {}", entry.path.escape_debug()),
        ))
    }

    // The largest first, so that no thread is left with it at the end.
    let mut order: Vec<_> = (0..sizes.len()).collect();
    order.sort_by_key(|payload| Reverse(sizes[*payload]));

    let next = AtomicUsize::new(0);
    let done = AtomicU64::new(0);
    let failed = AtomicBool::new(false);
    let seen: Vec<_> = wanted.iter().map(|_| AtomicBool::new(false)).collect();
    let work = || {
        let mut found = Vec::new();
        while let Some(payload) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
            let mut progress = |bytes| {
                options.check_cancelled()?;
                if failed.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let done = done.fetch_add(bytes, Ordering::Relaxed) + bytes;
                if let Some(report) = options.progress {
                    report(Progress {
                        phase: Phase::Unpacking,
                        done,
                        total,
                    });
                }
                Ok(())
            };
            let result = update.read_payload(*payload, &mut progress, &mut |entry, contents| {
                check_path(&entry)?;
                let Some(index) = wanted.iter().position(|wanted| wanted.matches(entry.path))
                else {
                    return Ok(());
                };
                if let Some(entry) = write_entry(&entry, contents, &wanted[index], staging)? {
                    seen[index].store(true, Ordering::Relaxed);
                    found.push(entry);
                }
                Ok(())
            });
            if let Err(error) = result {
                failed.store(true, Ordering::Relaxed);
                return Err(error);
            }
        }
        Ok(found)
    };

    let threads = thread::available_parallelism()
        .map_or(1, NonZeroUsize::get)
        .min(MAX_THREADS)
        .min(sizes.len());
    let results = thread::scope(|scope| {
        let spawn = |number| {
            thread::Builder::new()
                .name(format!("sugarplum-unpack-{number}"))
                .spawn_scoped(scope, work)
        };
        // If the system has no more threads, those that there are do the work.
        let others: Vec<_> = (1..threads)
            .map_while(|number| spawn(number).ok())
            .collect();
        let mut results = vec![work()];
        results.extend(others.into_iter().map(|thread| {
            thread
                .join()
                .unwrap_or_else(|panic| panic::resume_unwind(panic))
        }));
        results
    });

    let mut found = Vec::new();
    let mut error = None;
    for result in results {
        match result {
            Ok(more) => found.extend(more),
            // When one thread fails, the others stop with `Cancelled`.
            Err(other) if matches!(error, None | Some(Error::Cancelled)) => error = Some(other),
            Err(_) => {}
        }
    }
    if let Some(error) = error {
        return Err(error);
    }
    let missing = wanted
        .iter()
        .zip(&seen)
        .filter(|(_, seen)| !seen.load(Ordering::Relaxed));
    let missing: Vec<_> = missing.map(|(wanted, _)| wanted.describe()).collect();
    if missing.is_empty() {
        Ok(found)
    } else {
        Err(Error::Missing(missing))
    }
}

/// Writes a file, and says what it is or what a link is. A folder is nothing by itself: those that are needed are made for the files.
fn write_entry(
    entry: &Entry<'_>,
    contents: &mut dyn Contents,
    wanted: &Wanted<'_>,
    staging: &Path,
) -> Result<Option<Found>> {
    let place = wanted.place(entry.path).and_then(RelativePath::new);
    let path = place.ok_or_else(|| Error::damaged(PART, format!("{} has no place", entry.path)))?;
    let node = match entry.kind {
        EntryKind::Folder => return Ok(None),
        EntryKind::Other => {
            return Err(Error::unsupported(
                PART,
                format!("something else than a file at {}", entry.path),
            ));
        }
        EntryKind::Link { target } if path.may_link_to(target) => Node::Link {
            target: target.to_owned(),
        },
        EntryKind::Link { target } => {
            let problem = format!("the link {} leads to {}", entry.path, target.escape_debug());
            return Err(Error::damaged(PART, problem));
        }
        EntryKind::File => write_file(
            &staging.join(wanted.tree_name).join(path.as_str()),
            entry.path,
            contents,
            wanted,
        )?,
    };
    Ok(Some(Found {
        tree: wanted.tree,
        path,
        node,
    }))
}

/// Writes one file and hashes it on the way.
fn write_file(
    to: &Path,
    from: &str,
    contents: &mut dyn Contents,
    wanted: &Wanted<'_>,
) -> Result<Node> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder).map_err(write_error(folder))?;
    }
    let mut file = create_file(to).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => twice(from),
        _ => write_error(to)(error),
    })?;
    let mut hasher = Sha256::new();
    let mut size = 0;
    let mut magic = [0; 4];
    let mut write = |part: &[u8]| {
        if let Some(rest) = usize::try_from(size)
            .ok()
            .and_then(|size| magic.get_mut(size..))
        {
            let len = rest.len().min(part.len());
            rest[..len].copy_from_slice(&part[..len]);
        }
        size += part.len() as u64;
        hasher.update(part);
        file.write_all(part).map_err(write_error(to))
    };
    if let Some(change) = wanted.change {
        let mut whole = Vec::new();
        contents.read(&mut |part| {
            if whole.len() + part.len() > MAX_CHANGED_FILE {
                return Err(Error::damaged(PART, format!("{from} is too large")));
            }
            whole.extend(part);
            Ok(())
        })?;
        change_dependency(&mut whole, change)?;
        write(&whole)?;
    } else {
        contents.read(&mut write)?;
    }
    let executable = is_mach_o(magic);
    if executable {
        file.set_permissions(Permissions::from_mode(0o755))
            .map_err(write_error(to))?;
    }
    Ok(Node::File {
        hash: Hash::finish(hasher),
        size,
        executable,
    })
}

/// Makes the links of a tree, and gives its folders their mode.
fn finish_tree(path: &Path, tree: &Folder) -> Result<()> {
    let folder = |path: &Path| {
        let made = fs::create_dir_all(path)
            .and_then(|()| fs::set_permissions(path, Permissions::from_mode(0o755)));
        made.map_err(write_error(path))
    };
    folder(path)?;
    // The folders first, so that none is changed or made through a link.
    tree.walk(&mut |at, node| {
        if matches!(node, Node::Folder(_)) {
            folder(&path.join(at))
        } else {
            Ok(())
        }
    })?;
    tree.walk(&mut |at, node| match node {
        Node::Link { target } => {
            let at = path.join(at);
            symlink(target, &at).map_err(write_error(&at))
        }
        Node::Folder(_) | Node::File { .. } => Ok(()),
    })
}
