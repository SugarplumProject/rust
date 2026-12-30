//! The bytes of the headers in a `pbzx` file, which are big-endian.

use zerocopy::byteorder::big_endian::U64;
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

/// The start of the file.
#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawHeader {
    magic: [u8; 4],
    chunk_size: U64,
}

#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawChunkHeader {
    unpacked: U64,
    packed: U64,
}

pub(super) const HEADER_LEN: usize = size_of::<RawHeader>();
pub(super) const CHUNK_HEADER_LEN: usize = size_of::<RawChunkHeader>();

const _: () = assert!(HEADER_LEN == 12 && CHUNK_HEADER_LEN == 16);

/// The most bytes of a chunk, before it was packed. `None` if the file does not start like that.
pub(super) fn chunk_size(header: &[u8]) -> Option<u64> {
    let raw = RawHeader::ref_from_bytes(header).ok()?;
    (raw.magic == *b"pbzx").then(|| raw.chunk_size.get())
}

/// How many bytes a chunk has.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChunkHeader {
    pub(super) unpacked: u64,
    /// So many follow the header.
    pub(super) packed: u64,
}

impl ChunkHeader {
    /// `None` if the header is cut off.
    pub(super) fn decode(header: &[u8]) -> Option<Self> {
        let raw = RawChunkHeader::ref_from_bytes(header).ok()?;
        Some(Self {
            unpacked: raw.unpacked.get(),
            packed: raw.packed.get(),
        })
    }
}
