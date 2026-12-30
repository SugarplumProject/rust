//! HFS+ and HFSX volumes, as far as listing a folder and reading a file needs.
//!
//! `hfsplus` reads the catalog and the B-trees. Its own reader of a file borrows the volume, and knows only the first eight extents of
//! the file. So a file is an [`Extents`] here, which all threads can read and which also has the extents in the overflow file.

use std::sync::Arc;

use hfsplus::btree::{self, BTreeHeaderRecord};
use hfsplus::catalog::{self, CatalogRecord};
use hfsplus::volume::{ExtentDescriptor, ForkData, VolumeHeader};
use hfsplus::{DirEntry, EntryKind, HfsPlusError};

use crate::error::{Error, Result};
use crate::source::{Content, Cursor, Extents, Piece, Source, read_array};

mod raw;

const PART: &str = "the HFS+ volume";

/// A file or folder in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) name: String,
    pub(crate) folder: bool,
}

pub(crate) struct Volume {
    source: Source,
    header: VolumeHeader,
    catalog: BTreeHeaderRecord,
    overflow: BTreeHeaderRecord,
}

fn damaged(error: HfsPlusError) -> Error {
    match error {
        HfsPlusError::Io(error) => Error::reading(PART)(error),
        error => Error::damaged(PART, error.to_string()),
    }
}

/// Whether the source starts like an HFS+ volume.
pub(crate) fn is_volume(source: &Source) -> Result<bool> {
    /// Where the header of a volume is.
    const HEADER: u64 = 1024;
    if source.size() < HEADER + 512 {
        return Ok(false);
    }
    let signature: [u8; 2] = read_array(&**source, HEADER).map_err(Error::reading(PART))?;
    Ok(matches!(&signature, b"H+" | b"HX"))
}

impl Volume {
    pub(crate) fn open(source: &Source) -> Result<Self> {
        let mut reader = Cursor::new(Arc::clone(source));
        let header = VolumeHeader::parse(&mut reader).map_err(damaged)?;
        let mut tree =
            |fork| btree::read_btree_header(&mut reader, fork, header.block_size).map_err(damaged);
        let (catalog, overflow) = (tree(&header.catalog_file)?, tree(&header.extents_file)?);
        Ok(Self {
            source: Arc::clone(source),
            header,
            catalog,
            overflow,
        })
    }

    /// What is at a path, which has `/` between its names. The path of the top folder is empty.
    fn find(&self, path: &str) -> Result<CatalogRecord> {
        let mut reader = Cursor::new(Arc::clone(&self.source));
        catalog::resolve_path(&mut reader, &self.header, &self.catalog, path)
            .map(|(record, _)| record)
            .map_err(damaged)
    }

    /// The files and folders in a folder.
    pub(crate) fn list(&self, path: &str) -> Result<Vec<Item>> {
        let CatalogRecord::Folder(folder) = self.find(path)? else {
            return Err(Error::damaged(PART, format!("{path} is no folder")));
        };
        let mut reader = Cursor::new(Arc::clone(&self.source));
        let entries =
            catalog::list_directory(&mut reader, &self.header, &self.catalog, folder.folder_id)
                .map_err(damaged)?;
        let item = |entry: DirEntry| Item {
            name: String::from_utf16_lossy(&entry.name),
            folder: entry.kind == EntryKind::Directory,
        };
        Ok(entries.into_iter().map(item).collect())
    }

    /// The contents of a file.
    pub(crate) fn open_file(&self, path: &str) -> Result<Source> {
        let CatalogRecord::File(file) = self.find(path)? else {
            return Err(Error::damaged(PART, format!("{path} is no file")));
        };
        self.fork(file.file_id, &file.data_fork)
    }

    fn fork(&self, file: u32, fork: &ForkData) -> Result<Source> {
        let block_size = u64::from(self.header.block_size);
        let bytes = |blocks: u32| u64::from(blocks) * block_size;
        let covered = |blocks: u32| bytes(blocks) >= fork.logical_size;
        let mut pieces = Vec::new();
        let mut blocks: u32 = 0;
        let mut add = |runs: &[ExtentDescriptor; 8], mut blocks: u32| {
            for run in runs.iter().take_while(|run| run.block_count > 0) {
                pieces.push(Piece {
                    start: bytes(blocks),
                    len: bytes(run.block_count),
                    content: Content::At(bytes(run.start_block)),
                });
                blocks = blocks
                    .checked_add(run.block_count)
                    .ok_or_else(|| Error::damaged(PART, "a file has too many blocks"))?;
            }
            Ok(blocks)
        };
        blocks = add(&fork.extents, blocks)?;
        while !covered(blocks) {
            let more = self
                .overflow_runs(file, blocks)?
                .map(|runs| add(&runs, blocks))
                .transpose()?;
            // A record without runs would be found again and again.
            blocks = more.filter(|more| *more > blocks).ok_or_else(|| {
                Error::damaged(PART, "a file has fewer blocks than its size needs")
            })?;
        }
        let extents = Extents::new(Arc::clone(&self.source), pieces, fork.logical_size);
        Ok(Arc::new(extents.map_err(|error| {
            Error::damaged(PART, error.to_string())
        })?))
    }

    /// The runs of a file's data from this block of it on, from the overflow file.
    fn overflow_runs(&self, file: u32, first_block: u32) -> Result<Option<[ExtentDescriptor; 8]>> {
        let mut reader = Cursor::new(Arc::clone(&self.source));
        let compare = |record: &[u8]| {
            let key = raw::ExtentsKey::decode(record)
                .ok_or_else(|| HfsPlusError::InvalidBTree("a key is cut off".to_owned()))?;
            Ok(key.cmp(&raw::ExtentsKey::of_data(file, first_block)))
        };
        let Some((node, index)) =
            btree::search_btree(&mut reader, &self.overflow, &compare).map_err(damaged)?
        else {
            return Ok(None);
        };
        let runs = raw::runs(node.record_data(index).map_err(damaged)?);
        runs.map(Some)
            .ok_or_else(|| Error::damaged(PART, "a record of its extents is cut off"))
    }
}
