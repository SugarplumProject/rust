//! The bytes of a disk image's trailer and tables, which are big-endian.

use zerocopy::byteorder::big_endian::{U32, U64};
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

use super::{Chunk, Trailer};
use crate::source::{Content, Piece};

/// The trailer takes the last sector of the file.
pub(super) const TRAILER_SIZE: u64 = size_of::<RawTrailer>() as u64;

const SECTOR: u64 = 512;

const KIND_ZEROS: u32 = 0;
const KIND_STORED: u32 = 1;
/// Free space, which nobody has written to.
const KIND_IGNORED: u32 = 2;
const KIND_COMMENT: u32 = 0x7fff_fffe;
const KIND_END: u32 = 0xffff_ffff;

#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawTrailer {
    magic: [u8; 4],
    _version_to_running_offset: [u8; 20],
    data_offset: U64,
    _data_and_resource_forks: [u8; 28],
    segment_count: U32,
    _segment_id_and_checksum: [u8; 152],
    property_list_offset: U64,
    property_list_len: U64,
    _checksum_to_end: [u8; 280],
}

const _: () = assert!(size_of::<RawTrailer>() == 512);
const _: () = assert!(std::mem::offset_of!(RawTrailer, segment_count) == 60);
const _: () = assert!(std::mem::offset_of!(RawTrailer, property_list_offset) == 216);

/// The start of a partition's table.
#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawTable {
    magic: [u8; 4],
    _version: U32,
    first_sector: U64,
    _sector_count_to_checksum: [u8; 184],
    chunk_count: U32,
}

const _: () = assert!(size_of::<RawTable>() == 204);

#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawChunk {
    kind: U32,
    _comment: U32,
    sector: U64,
    sector_count: U64,
    offset: U64,
    len: U64,
}

const _: () = assert!(size_of::<RawChunk>() == 40);

impl Trailer {
    /// `None` if the bytes are no trailer.
    pub(super) fn decode(bytes: &[u8; size_of::<RawTrailer>()]) -> Option<Self> {
        let raw = RawTrailer::ref_from_bytes(bytes)
            .ok()
            .filter(|raw| raw.magic == *b"koly")?;
        Some(Self {
            data: raw.data_offset.get(),
            property_list: raw.property_list_offset.get(),
            property_list_len: raw.property_list_len.get(),
            segments: raw.segment_count.get(),
        })
    }
}

/// Where a table's partition starts on the disk, in bytes, and its chunks. The start of a chunk counts from there, and its offset from
/// the start of the image's data. A chunk whose numbers don't make sense is `None`, and so is a table that is cut off.
pub(super) fn decode_table(bytes: &[u8]) -> Option<(u64, impl Iterator<Item = Option<Chunk>>)> {
    let (table, rest) = RawTable::ref_from_prefix(bytes)
        .ok()
        .filter(|(table, _)| table.magic == *b"mish")?;
    let count = usize::try_from(table.chunk_count.get()).ok()?;
    let (chunks, _) = <[RawChunk]>::ref_from_prefix_with_elems(rest, count).ok()?;
    Some((
        table.first_sector.get().checked_mul(SECTOR)?,
        chunks.iter().map(decode_chunk),
    ))
}

fn decode_chunk(raw: &RawChunk) -> Option<Chunk> {
    let start = raw.sector.get().checked_mul(SECTOR);
    let len = raw.sector_count.get().checked_mul(SECTOR);
    let content = match raw.kind.get() {
        KIND_ZEROS | KIND_IGNORED => Content::Zeros,
        KIND_STORED => Content::At(raw.offset.get()),
        KIND_COMMENT => return Some(Chunk::Comment),
        KIND_END => return Some(Chunk::End),
        kind => return Some(Chunk::Compressed(kind)),
    };
    if raw.kind.get() == KIND_STORED && len != Some(raw.len.get()) {
        return None;
    }
    Some(Chunk::Piece(Piece {
        start: start?,
        len: len?,
        content,
    }))
}
