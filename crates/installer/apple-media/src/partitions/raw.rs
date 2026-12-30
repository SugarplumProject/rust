//! The bytes of partition maps: Apple's are big-endian, and those of a GUID partition table little-endian.

use zerocopy::byteorder::{big_endian, little_endian};
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

use super::Partition;

/// The most entries of a map that are looked at. Real maps have at most 128.
pub(super) const MAX_ENTRIES: u32 = 1024;

/// `48465300-0000-11AA-AA11-00306543ECAC`, the type of an HFS+ partition, as it is stored.
const GUID_HFS: [u8; 16] = [
    0, 0x53, 0x46, 0x48, 0, 0, 0xaa, 0x11, 0xaa, 0x11, 0, 0x30, 0x65, 0x43, 0xec, 0xac,
];

/// The start of the first block of a disk with an Apple partition map.
#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawDriverMap {
    magic: [u8; 2],
    block_size: big_endian::U16,
}

#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawAppleEntry {
    magic: [u8; 2],
    _reserved: [u8; 2],
    entry_count: big_endian::U32,
    first_block: big_endian::U32,
    block_count: big_endian::U32,
    _name: [u8; 32],
    kind: [u8; 32],
}

const _: () = assert!(size_of::<RawAppleEntry>() == 80);

#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawGuidHeader {
    magic: [u8; 8],
    _revision_to_disk_guid: [u8; 64],
    first_entry: little_endian::U64,
    entry_count: little_endian::U32,
    entry_size: little_endian::U32,
}

const _: () = assert!(size_of::<RawGuidHeader>() == 88);

#[derive(FromBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RawGuidEntry {
    kind: [u8; 16],
    _guid: [u8; 16],
    first_sector: little_endian::U64,
    last_sector: little_endian::U64,
}

const _: () = assert!(size_of::<RawGuidEntry>() == 48);

/// The size of the blocks that an Apple partition map counts in, if the disk starts like one that has it.
pub(super) fn apple_block_size(bytes: &[u8; size_of::<RawDriverMap>()]) -> Option<u16> {
    let raw = RawDriverMap::ref_from_bytes(bytes)
        .ok()
        .filter(|raw| raw.magic == *b"ER")?;
    Some(raw.block_size.get()).filter(|size| matches!(size, 512 | 1024 | 2048 | 4096))
}

/// How many entries the map has, and the partition if it is an HFS+ one. `None` if the bytes are no entry.
pub(super) fn decode_apple_entry(
    bytes: &[u8; size_of::<RawAppleEntry>()],
    block: u16,
) -> Option<(u32, Option<Partition>)> {
    let raw = RawAppleEntry::ref_from_bytes(bytes)
        .ok()
        .filter(|raw| raw.magic == *b"PM")?;
    let bytes = |blocks: big_endian::U32| u64::from(blocks.get()) * u64::from(block);
    let kind = raw.kind.split(|byte| *byte == 0).next();
    let hfs = matches!(kind, Some(b"Apple_HFS" | b"Apple_HFSX"));
    Some((
        raw.entry_count.get(),
        hfs.then(|| Partition {
            start: bytes(raw.first_block),
            len: bytes(raw.block_count),
        }),
    ))
}

/// Where the entries of a GUID partition table are.
#[derive(Clone, Copy, Debug)]
pub(super) struct GuidTable {
    /// The first byte of the first one. If its sector is a number that no disk has, this is beyond the end of any disk.
    pub(super) first_entry: u64,
    pub(super) count: u32,
    pub(super) entry_size: u32,
}

impl GuidTable {
    /// `None` if the bytes are no header.
    pub(super) fn decode(bytes: &[u8; size_of::<RawGuidHeader>()], sector: u64) -> Option<Self> {
        let raw = RawGuidHeader::ref_from_bytes(bytes)
            .ok()
            .filter(|raw| raw.magic == *b"EFI PART")?;
        Some(Self {
            first_entry: raw.first_entry.get().saturating_mul(sector),
            count: raw.entry_count.get(),
            entry_size: raw.entry_size.get(),
        })
    }
}

/// The partition of an entry, if it is an HFS+ one.
pub(super) fn decode_guid_entry(
    bytes: &[u8; size_of::<RawGuidEntry>()],
    sector: u64,
) -> Option<Partition> {
    let raw = RawGuidEntry::ref_from_bytes(bytes)
        .ok()
        .filter(|raw| raw.kind == GUID_HFS)?;
    let sectors = raw
        .last_sector
        .get()
        .checked_sub(raw.first_sector.get())?
        .checked_add(1)?;
    Some(Partition {
        start: raw.first_sector.get().checked_mul(sector)?,
        len: sectors.checked_mul(sector)?,
    })
}
