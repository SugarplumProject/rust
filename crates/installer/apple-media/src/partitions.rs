//! The HFS+ volumes of a disk: in an Apple partition map, in a GUID partition table, or the disk as a whole.

use std::sync::Arc;

use crate::error::{Error, Result};
use crate::hfs;
use crate::source::{Source, read_array, slice};

mod raw;

const PART: &str = "the partition map";

/// A partition that has an HFS+ volume, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Partition {
    start: u64,
    len: u64,
}

/// The volumes, which can be none.
pub(crate) fn hfs_volumes(disk: &Source) -> Result<Vec<Source>> {
    if hfs::is_volume(disk)? {
        return Ok(vec![Arc::clone(disk)]);
    }
    let mut partitions = apple_partitions(disk)?;
    if partitions.is_empty() {
        partitions = guid_partitions(disk)?;
    }
    let volume = |partition: &Partition| {
        slice(disk, partition.start, partition.len)
            .map_err(|error| Error::damaged(PART, error.to_string()))
    };
    partitions.iter().map(volume).collect()
}

/// `N` bytes at `offset`, or `None` if the disk is too small.
fn read_if_there<const N: usize>(disk: &Source, offset: u64) -> Result<Option<[u8; N]>> {
    if offset
        .checked_add(N as u64)
        .is_none_or(|end| end > disk.size())
    {
        return Ok(None);
    }
    read_array(&**disk, offset)
        .map(Some)
        .map_err(Error::reading(PART))
}

/// Those in an Apple partition map, whose entries have a block each, from the second block on.
fn apple_partitions(disk: &Source) -> Result<Vec<Partition>> {
    let Some(first) = read_if_there(disk, 0)? else {
        return Ok(Vec::new());
    };
    for block in [raw::apple_block_size(&first).unwrap_or(512), 512] {
        let mut found = Vec::new();
        let mut count = 1;
        let mut index = 0;
        while index < count {
            index += 1;
            let Some(entry) = read_if_there(disk, u64::from(index) * u64::from(block))? else {
                break;
            };
            let Some(entry) = raw::decode_apple_entry(&entry, block) else {
                break;
            };
            count = entry.0.min(raw::MAX_ENTRIES);
            found.extend(entry.1);
        }
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

/// Those in a GUID partition table, whose header is in the second sector.
fn guid_partitions(disk: &Source) -> Result<Vec<Partition>> {
    for sector in [512, 4096] {
        let Some(header) = read_if_there(disk, sector)?
            .as_ref()
            .and_then(|header| raw::GuidTable::decode(header, sector))
        else {
            continue;
        };
        let mut found = Vec::new();
        for index in 0..u64::from(header.count.min(raw::MAX_ENTRIES)) {
            let offset = header
                .first_entry
                .checked_add(index * u64::from(header.entry_size));
            let offset = offset.ok_or_else(|| {
                Error::damaged(PART, "its entries are beyond the end of the disk")
            })?;
            let Some(entry) = read_if_there(disk, offset)? else {
                return Err(Error::damaged(
                    PART,
                    "its entries are beyond the end of the disk",
                ));
            };
            found.extend(raw::decode_guid_entry(&entry, sector));
        }
        return Ok(found);
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes an entry of an Apple partition map.
    fn apple_entry(disk: &mut [u8], at: usize, kind: &str, start: u32, blocks: u32) {
        let numbers = [0x504d_0000, 2, start, blocks];
        let numbers = numbers.iter().flat_map(|number: &u32| number.to_be_bytes());
        for (to, from) in disk[at..].iter_mut().zip(numbers) {
            *to = from;
        }
        disk[at + 48..][..kind.len()].copy_from_slice(kind.as_bytes());
    }

    /// A disk as `createinstallmedia` makes it: with a map in blocks of 512 bytes and one in blocks of 2048 between its entries.
    /// Both say that the volume is at 16384, and it has 8192 bytes.
    fn two_maps(block_size: u16) -> Vec<u8> {
        let mut disk = vec![0; 32 << 10];
        disk[..2].copy_from_slice(b"ER");
        disk[2..4].copy_from_slice(&block_size.to_be_bytes());
        for block in [512, 2048] {
            let blocks = |bytes: usize| (bytes / block) as u32;
            apple_entry(&mut disk, block, "Apple_partition_map", 1, 2);
            apple_entry(
                &mut disk,
                2 * block,
                "Apple_HFS",
                blocks(16384),
                blocks(8192),
            );
        }
        disk
    }

    fn apple(disk: Vec<u8>) -> Vec<Partition> {
        apple_partitions(&(Arc::new(disk) as Source)).unwrap()
    }

    #[test]
    fn two_apple_maps_are_not_mixed() {
        let volume = Partition {
            start: 16384,
            len: 8192,
        };
        for block_size in [512, 2048, 0, 77] {
            assert_eq!(apple(two_maps(block_size)), [volume], "{block_size}");
        }
        // The other map is used if the one that the disk names has no volume.
        let mut disk = two_maps(2048);
        apple_entry(&mut disk, 2 * 2048, "Apple_Free\0", 8, 4);
        assert_eq!(apple(disk), [volume]);
    }

    #[test]
    fn the_number_of_entries_is_not_trusted() {
        let mut disk = two_maps(512);
        disk[512 + 4..][..4].fill(0xff);
        disk[1024 + 4..][..4].fill(0xff);
        // The third block has no entry.
        assert_eq!(apple(disk).len(), 1);

        let mut table = vec![0; 4096];
        table[512..520].copy_from_slice(b"EFI PART");
        for (first, count, size) in [(2, u32::MAX, 128), (u64::MAX, 1, 128), (2, 2, u32::MAX)] {
            table[512 + 72..][..8].copy_from_slice(&u64::to_le_bytes(first));
            table[512 + 80..][..4].copy_from_slice(&u32::to_le_bytes(count));
            table[512 + 84..][..4].copy_from_slice(&u32::to_le_bytes(size));
            let disk: Source = Arc::new(table.clone());
            assert!(matches!(guid_partitions(&disk), Err(Error::Damaged { .. })));
        }
    }
}
