//! A payload of the software update: an Apple Archive in `pbzx` chunks.
//!
//! `apple-aar` unpacks the chunks and reads the archive. It takes any length that the file gives, and a chunk is in memory as a whole.
//! So [`Framed`] is between it and the file, and stops at a chunk that is too large or cut off before the crate sees it.
//!
//! The archives of Big Sur have no hashes, and the chunks no checksums. Only the hashes of a [`Release`](crate::Release) show that
//! something is damaged but can still be unpacked.

use std::cell::RefCell;
use std::io::{self, Read};

use apple_aar::{EntryKind as ArchiveKind, Limits};

use crate::error::{Error, Result};
use crate::update::{Contents, Entry, EntryKind};

mod raw;

const PART: &str = "a payload";

/// The most bytes that a chunk may have, before and after it is unpacked. Apple's have 8 MiB.
const MAX_CHUNK: u64 = 64 << 20;

/// How many bytes of a file are handed on at once.
const BUFFER_LEN: usize = 256 << 10;

type Report<'a> = &'a mut dyn FnMut(u64) -> Result<()>;

/// The bytes of a payload, which are checked to be whole chunks of a reasonable size.
struct Framed<'a, R> {
    input: R,
    /// Is told of the bytes that are done, after each chunk.
    progress: Report<'a>,
    /// What went wrong here. The crate gets only an I/O error, and wraps it.
    failure: &'a RefCell<Option<Error>>,
    /// The header of the payload or of the current chunk, and how much of it is handed on.
    header: Vec<u8>,
    at: usize,
    /// How many bytes of the current chunk are left.
    left: u64,
    /// The most bytes of a chunk, once the header of the payload was read.
    chunk_size: Option<u64>,
}

impl<R: Read> Framed<'_, R> {
    fn read_checked(&mut self, buffer: &mut [u8]) -> Result<usize> {
        if self.at == self.header.len() && self.left == 0 && !self.next_header()? {
            return Ok(0);
        }
        let rest = &self.header[self.at..];
        if !rest.is_empty() {
            let len = rest.len().min(buffer.len());
            buffer[..len].copy_from_slice(&rest[..len]);
            self.at += len;
            return Ok(len);
        }
        let len = usize::try_from(self.left)
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        let len = self
            .input
            .read(&mut buffer[..len])
            .map_err(Error::reading(PART))?;
        if len == 0 && !buffer.is_empty() {
            return Err(Error::damaged(PART, "it is cut off"));
        }
        self.left -= len as u64;
        if self.left == 0 {
            // The header is still the one of this chunk.
            let packed = raw::ChunkHeader::decode(&self.header).map_or(0, |chunk| chunk.packed);
            (self.progress)(packed + raw::CHUNK_HEADER_LEN as u64)?;
        }
        Ok(len)
    }

    /// Reads the header of the payload or of the next chunk. Returns `false` at the end.
    fn next_header(&mut self) -> Result<bool> {
        let len = if self.chunk_size.is_none() {
            raw::HEADER_LEN
        } else {
            raw::CHUNK_HEADER_LEN
        };
        self.at = 0;
        self.header.clear();
        self.input
            .by_ref()
            .take(len as u64)
            .read_to_end(&mut self.header)
            .map_err(Error::reading(PART))?;
        let Some(chunk_size) = self.chunk_size else {
            let size = raw::chunk_size(&self.header)
                .ok_or_else(|| Error::damaged(PART, "it does not start with pbzx"))?;
            if size > MAX_CHUNK {
                return Err(Error::damaged(PART, "its chunks are too large"));
            }
            self.chunk_size = Some(size);
            (self.progress)(raw::HEADER_LEN as u64)?;
            return Ok(true);
        };
        if self.header.is_empty() {
            return Ok(false);
        }
        let raw::ChunkHeader { unpacked, packed } = raw::ChunkHeader::decode(&self.header)
            .ok_or_else(|| Error::damaged(PART, "it is cut off"))?;
        // A chunk that would not get smaller is stored, so none is larger than what it unpacks to.
        if packed == 0 || packed > unpacked || unpacked > chunk_size {
            return Err(Error::damaged(PART, "the size of a chunk is wrong"));
        }
        self.left = packed;
        Ok(true)
    }
}

impl<R: Read> Read for Framed<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read_checked(buffer).map_err(|error| {
            let message = error.to_string();
            *self.failure.borrow_mut() = Some(error);
            io::Error::other(message)
        })
    }
}

/// The contents of an entry that the crate has just reached.
struct ArchiveContents<'a, 'e, R> {
    entry: &'a mut apple_aar::Entry<'e, R>,
    buffer: &'a mut [u8],
    failure: &'a RefCell<Option<Error>>,
}

impl<R: Read> Contents for ArchiveContents<'_, '_, R> {
    fn read(&mut self, take: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        if self.entry.header().data_size().is_none() {
            return Err(Error::damaged(PART, "a file has no contents"));
        }
        let mut data = self
            .entry
            .verified_data()
            .map_err(|error| failed(self.failure, &error))?;
        loop {
            let len = data
                .read(self.buffer)
                .map_err(|error| failed(self.failure, &error))?;
            if len == 0 {
                return Ok(());
            }
            take(&self.buffer[..len])?;
        }
    }
}

/// What an error of the crate means: what went wrong below it, or that the archive is damaged.
fn failed(failure: &RefCell<Option<Error>>, error: &dyn std::error::Error) -> Error {
    failure
        .take()
        .unwrap_or_else(|| Error::damaged(PART, error.to_string()))
}

/// Hands every entry of a payload to `visit`, as [`SoftwareUpdate::read_payload`](crate::SoftwareUpdate::read_payload) says.
pub(crate) fn read(
    input: impl Read,
    progress: Report<'_>,
    visit: &mut dyn FnMut(Entry<'_>, &mut dyn Contents) -> Result<()>,
) -> Result<()> {
    let failure = RefCell::new(None);
    let framed = Framed {
        input,
        progress,
        failure: &failure,
        header: Vec::new(),
        at: 0,
        left: 0,
        chunk_size: None,
    };
    // What comes before the contents of a file is kept in memory. That can only be its extended attributes, which are small.
    let mut limits = Limits::default();
    limits.max_blob = 1 << 20;
    limits.max_entry_blobs = 4 << 20;
    let mut entries =
        apple_aar::open_with_limits(framed, limits).map_err(|error| failed(&failure, &error))?;
    let mut buffer = vec![0; BUFFER_LEN];
    while let Some(entry) = entries.next() {
        let mut entry = entry.map_err(|error| failed(&failure, &error))?;
        let text = |bytes: Option<&[u8]>, problem| {
            let text = bytes.and_then(|bytes| str::from_utf8(bytes).ok());
            text.map(str::to_owned)
                .ok_or_else(|| Error::damaged(PART, problem))
        };
        let header = entry.header();
        let path = text(
            header.path(),
            "an entry has no path, or one that is not UTF-8",
        )?;
        let archive_kind = header.kind();
        let target = match archive_kind {
            Some(ArchiveKind::Symlink) => text(
                header.link_target(),
                "a link leads nowhere, or its target is not UTF-8",
            )?,
            _ => String::new(),
        };
        let kind = match archive_kind {
            Some(ArchiveKind::File) => EntryKind::File,
            Some(ArchiveKind::Directory) => EntryKind::Folder,
            Some(ArchiveKind::Symlink) => EntryKind::Link { target: &target },
            _ => EntryKind::Other,
        };
        let mut contents = ArchiveContents {
            entry: &mut entry,
            buffer: &mut buffer,
            failure: &failure,
        };
        visit(Entry { path: &path, kind }, &mut contents)?;
    }
    Ok(())
}
