//! The bytes of the records in the extents overflow file, which are big-endian.

use hfsplus::extents::FORK_TYPE_DATA;
use hfsplus::volume::ExtentDescriptor;
use zerocopy::byteorder::big_endian::{U16, U32};
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

/// The key of a record, with its length in front.
#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawKey {
    _len: U16,
    fork: u8,
    _pad: u8,
    file: U32,
    first_block: U32,
}

#[derive(Clone, Copy, FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawRun {
    start_block: U32,
    block_count: U32,
}

/// A record of a leaf. All keys have the same length, so the runs have a fixed place.
#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawRecord {
    _key: RawKey,
    runs: [RawRun; 8],
}

const _: () = assert!(size_of::<RawKey>() == 12 && size_of::<RawRecord>() == 76);

/// A key. The tree is sorted by its fields, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ExtentsKey {
    file: u32,
    fork: u8,
    first_block: u32,
}

impl ExtentsKey {
    /// The one of a file's data fork, from this block of it on.
    pub(super) const fn of_data(file: u32, first_block: u32) -> Self {
        Self {
            file,
            fork: FORK_TYPE_DATA,
            first_block,
        }
    }

    /// `None` if the record is cut off.
    pub(super) fn decode(record: &[u8]) -> Option<Self> {
        let (key, _) = RawKey::ref_from_prefix(record).ok()?;
        Some(Self {
            file: key.file.get(),
            fork: key.fork,
            first_block: key.first_block.get(),
        })
    }
}

/// `None` if the record is cut off.
pub(super) fn runs(record: &[u8]) -> Option<[ExtentDescriptor; 8]> {
    let (record, _) = RawRecord::ref_from_prefix(record).ok()?;
    Some(record.runs.map(|run| ExtentDescriptor {
        start_block: run.start_block.get(),
        block_count: run.block_count.get(),
    }))
}
