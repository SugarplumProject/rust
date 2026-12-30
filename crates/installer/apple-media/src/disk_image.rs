//! Apple's disk images (UDIF, `.dmg`).
//!
//! An image has its data first, then an XML property list that says where the data of each partition is, and last a trailer of 512
//! bytes. The property list has a table for each partition, whose chunks are stored as they are, are zeros, or are compressed.
//! Apple doesn't compress `SharedSupport.dmg`, because what is in it is compressed already.

use std::sync::Arc;

use plist::Value;

use crate::error::{Error, Result};
use crate::source::{Content, Extents, Piece, Source, read_array};

mod raw;

const PART: &str = "the disk image";

/// Far more than the property list of an image that is not compressed takes.
const MAX_PROPERTY_LIST: u64 = 16 << 20;

/// The largest disk that an image may describe. Zeros take no space in an image, so its own size is no limit.
const MAX_DISK: u64 = 64 << 30;

/// Where the parts of an image are in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Trailer {
    /// What the offsets of the chunks count from.
    data: u64,
    property_list: u64,
    property_list_len: u64,
    segments: u32,
}

/// What a chunk of a partition is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chunk {
    /// Stored bytes at an offset of the image's data, or zeros.
    Piece(Piece),
    /// A comment, which has no data.
    Comment,
    /// The end of the table.
    End,
    /// Of a kind that this crate does not read, by its number.
    Compressed(u32),
}

/// The disk in an image, with its partition map, or `None` if the source is no image.
pub(crate) fn open(source: &Source) -> Result<Option<Source>> {
    /// The table of each partition, from the property list.
    fn tables(xml: &[u8]) -> Result<Vec<Vec<u8>>> {
        let list = Value::from_reader_xml(xml)
            .map_err(|error| Error::damaged(PART, format!("its property list: {error}")))?;
        list.as_dictionary()
            .and_then(|root| {
                root.get("resource-fork")?
                    .as_dictionary()?
                    .get("blkx")?
                    .as_array()
            })
            .and_then(|partitions| {
                let table = |partition: &Value| {
                    partition
                        .as_dictionary()?
                        .get("Data")?
                        .as_data()
                        .map(<[u8]>::to_vec)
                };
                partitions.iter().map(table).collect()
            })
            .ok_or_else(|| Error::damaged(PART, "its property list has no partitions"))
    }

    let Some(at) = source.size().checked_sub(raw::TRAILER_SIZE) else {
        return Ok(None);
    };
    let Some(trailer) = Trailer::decode(&read_array(&**source, at).map_err(Error::reading(PART))?)
    else {
        return Ok(None);
    };
    if trailer.segments > 1 {
        return Err(Error::unsupported(PART, "several segments"));
    }
    if trailer.property_list_len > MAX_PROPERTY_LIST {
        return Err(Error::damaged(PART, "its property list is too large"));
    }
    let len = usize::try_from(trailer.property_list_len)
        .map_err(|_| Error::damaged(PART, "its property list is too large"))?;
    if trailer
        .property_list
        .checked_add(trailer.property_list_len)
        .is_none_or(|end| end > at)
    {
        return Err(Error::damaged(
            PART,
            "its property list is beyond the end of the file",
        ));
    }
    let mut xml = vec![0; len];
    source
        .read_exact_at(trailer.property_list, &mut xml)
        .map_err(Error::reading(PART))?;

    let mut pieces = Vec::new();
    for table in tables(&xml)? {
        let (first, chunks) = raw::decode_table(&table)
            .ok_or_else(|| Error::damaged(PART, "a table of its chunks is cut off"))?;
        for chunk in chunks {
            match chunk.ok_or_else(|| Error::damaged(PART, "a chunk is too large"))? {
                Chunk::Comment => {}
                Chunk::End => break,
                Chunk::Compressed(kind) => {
                    return Err(Error::unsupported(
                        PART,
                        format!("compressed chunks (type {kind:#010x})"),
                    ));
                }
                Chunk::Piece(piece) => {
                    let start = first
                        .checked_add(piece.start)
                        .filter(|start| *start <= MAX_DISK && piece.len <= MAX_DISK - start);
                    let start = start.ok_or_else(|| {
                        Error::damaged(PART, "it describes a disk that is too large")
                    })?;
                    let content = match piece.content {
                        Content::Zeros => Content::Zeros,
                        Content::At(offset) => Content::At(
                            offset
                                .checked_add(trailer.data)
                                .ok_or_else(|| Error::damaged(PART, "a chunk is beyond its end"))?,
                        ),
                    };
                    pieces.push(Piece {
                        start,
                        content,
                        ..piece
                    });
                }
            }
        }
    }
    let size = pieces
        .iter()
        .map(|piece| piece.start + piece.len)
        .max()
        .unwrap_or(0);
    let disk = Extents::new(Arc::clone(source), pieces, size)
        .map_err(|error| Error::damaged(PART, error.to_string()))?;
    Ok(Some(Arc::new(disk)))
}
