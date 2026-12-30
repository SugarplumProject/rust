//! Making volumes, disks and disk images.

use std::collections::BTreeMap;

/// The blocks of a volume.
const BLOCK: usize = 512;
/// The nodes of its B-trees.
const NODE: usize = 2048;
/// Where the sectors of a disk image's partitions start.
const SECTOR: usize = 512;

/// Big-endian numbers one after the other.
macro_rules! big {
    ($($number:expr),* $(,)?) => { [$($number.to_be_bytes().as_slice()),*].concat() };
}

/// An HFS+ volume.
#[derive(Default)]
pub struct Volume {
    files: BTreeMap<String, Vec<u8>>,
    scattered: bool,
}

/// A record of a B-tree, with the key that it is sorted by.
type Record<K> = (K, Vec<u8>);

/// Where the B-trees of a volume are, for the tests that break them.
pub struct Built {
    pub bytes: Vec<u8>,
    pub overflow: usize,
    pub catalog: usize,
}

impl Volume {
    /// A volume whose files are in one piece each.
    pub fn new(files: &[(&str, &[u8])]) -> Self {
        let files = files
            .iter()
            .map(|(path, contents)| ((*path).to_owned(), contents.to_vec()));
        Self {
            files: files.collect(),
            scattered: false,
        }
    }

    /// The same with files whose blocks are all apart from each other, so that most are in the overflow file.
    pub fn scattered(files: &[(&str, &[u8])]) -> Self {
        Self {
            scattered: true,
            ..Self::new(files)
        }
    }

    pub fn build(&self) -> Built {
        let mut bytes = vec![0; 4 * BLOCK];
        let mut catalog: Vec<Record<(u32, String)>> = Vec::new();
        let mut overflow: Vec<Record<(u32, u32)>> = Vec::new();
        let mut folders = BTreeMap::from([(String::new(), 2_u32)]);
        let mut next = 16;
        catalog.extend(folder(1, "Made up", 2));

        for (path, contents) in &self.files {
            let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
            let mut at = String::new();
            for part in parent.split('/').filter(|part| !part.is_empty()) {
                let above = folders[&at];
                at = format!("{at}/{part}");
                folders.entry(at.clone()).or_insert_with(|| {
                    next += 1;
                    catalog.extend(folder(above, part, next));
                    next
                });
            }
            next += 1;
            let mut runs = Vec::new();
            if self.scattered {
                for block in contents.chunks(BLOCK) {
                    runs.push(append(&mut bytes, block));
                    append(&mut bytes, &[0xee; BLOCK]);
                }
            } else if !contents.is_empty() {
                runs.push(append(&mut bytes, contents));
            }
            let key = (folders[&at], name.to_lowercase());
            let mut record = catalog_key(folders[&at], name);
            record.extend(big![2_u16, 0_u16, 0_u32, next]);
            record.extend([0; 5 * 4 + 8]);
            record.extend(big![0_u16, 0o100_644_u16, 0_u32]);
            record.extend([0; 32 + 8]);
            let mut inline = runs.split_off(runs.len().min(8));
            std::mem::swap(&mut inline, &mut runs);
            record.extend(fork(contents.len(), &inline));
            record.extend(fork(0, &[]));
            catalog.push((key, record));
            for (index, runs) in runs.chunks(8).enumerate() {
                let first = 8 + 8 * index as u32;
                let mut record = big![10_u16, 0_u16, next, first];
                record.extend(run_list(runs));
                overflow.push(((next, first), record));
            }
        }

        let mut header = b"H+".to_vec();
        header.extend(big![4_u16]);
        header.resize(40, 0);
        header.extend(big![BLOCK as u32]);
        header.resize(112 + 80, 0);
        let mut place = |tree: Vec<u8>| {
            let run = append(&mut bytes, &tree);
            header.extend(fork(tree.len(), &[run]));
            run.0 as usize * BLOCK
        };
        let overflow = place(tree(overflow, 10));
        let catalog = place(tree(catalog, 516));
        bytes[1024..][..header.len()].copy_from_slice(&header);
        Built {
            bytes,
            overflow,
            catalog,
        }
    }
}

/// Adds whole blocks, and returns the first one and how many they are.
fn append(bytes: &mut Vec<u8>, contents: &[u8]) -> (u32, u32) {
    let start = bytes.len() / BLOCK;
    bytes.extend(contents);
    bytes.resize(bytes.len().next_multiple_of(BLOCK), 0);
    (start as u32, (bytes.len() / BLOCK - start) as u32)
}

fn run_list(runs: &[(u32, u32)]) -> Vec<u8> {
    let mut list: Vec<u8> = runs
        .iter()
        .flat_map(|(start, count)| big![start, count])
        .collect();
    list.resize(64, 0);
    list
}

fn fork(size: usize, runs: &[(u32, u32)]) -> Vec<u8> {
    // The number of blocks is wrong for a file with overflow, but nobody reads it.
    let blocks: u32 = runs.iter().map(|run| run.1).sum();
    [big![size as u64, 0_u32, blocks], run_list(runs)].concat()
}

fn catalog_key(parent: u32, name: &str) -> Vec<u8> {
    let name: Vec<u16> = name.encode_utf16().collect();
    let mut key = big![6 + 2 * name.len() as u16, parent, name.len() as u16];
    key.extend(name.iter().flat_map(|unit| unit.to_be_bytes()));
    key
}

/// The two records of a folder: by its name, and by its number.
fn folder(parent: u32, name: &str, id: u32) -> [Record<(u32, String)>; 2] {
    let mut record = catalog_key(parent, name);
    record.extend(big![1_u16, 0_u16, 0_u32, id]);
    record.resize(record.len() + 76, 0);
    let mut thread = catalog_key(id, "");
    thread.extend(big![3_u16, 0_u16]);
    thread.extend(&catalog_key(parent, name)[2..]);
    [
        ((parent, name.to_lowercase()), record),
        ((id, String::new()), thread),
    ]
}

/// A B-tree with one level of leaves, and a root above them if there are several.
fn tree<K: Ord>(mut records: Vec<Record<K>>, max_key: u16) -> Vec<u8> {
    records.sort_by(|(one, _), (other, _)| one.cmp(other));
    let count = records.len() as u32;
    let mut leaves: Vec<Vec<Vec<u8>>> = Vec::new();
    for (_, record) in records {
        let used = |leaf: &Vec<Vec<u8>>| leaf.iter().map(|record| record.len() + 2).sum::<usize>();
        match leaves.last_mut() {
            Some(leaf) if used(leaf) + record.len() + 2 + 16 <= NODE => leaf.push(record),
            _ => leaves.push(vec![record]),
        }
    }
    let last = leaves.len() as u32;
    let mut nodes = Vec::new();
    for (index, leaf) in leaves.iter().enumerate() {
        let next = if index + 1 < leaves.len() {
            index as u32 + 2
        } else {
            0
        };
        nodes.extend(node(next, 0xff, 1, leaf));
    }
    let (mut root, mut depth) = (u32::from(last > 0), u16::from(last > 0));
    if last > 1 {
        let pointer = |(index, leaf): (usize, &Vec<Vec<u8>>)| {
            let len = 2 + usize::from(u16::from_be_bytes([leaf[0][0], leaf[0][1]]));
            [&leaf[0][..len], &(index as u32 + 1).to_be_bytes()].concat()
        };
        let pointers: Vec<_> = leaves.iter().enumerate().map(pointer).collect();
        nodes.extend(node(0, 0, 2, &pointers));
        (root, depth) = (last + 1, 2);
    }
    let total = 1 + (nodes.len() / NODE) as u32;
    let mut header = big![
        depth,
        root,
        count,
        u32::from(last > 0),
        last,
        NODE as u16,
        max_key,
        total
    ];
    header.resize(106, 0);
    // Names are compared without case.
    header[37] = 0xcf;
    [node(0, 1, 0, &[header]), nodes].concat()
}

fn node(next: u32, kind: u8, height: u8, records: &[Vec<u8>]) -> Vec<u8> {
    let mut node = big![next, 0_u32, kind, height, records.len() as u16, 0_u16];
    let mut offsets = Vec::new();
    for record in records {
        offsets.push(node.len() as u16);
        node.extend(record);
    }
    offsets.push(node.len() as u16);
    assert!(
        node.len() + 2 * offsets.len() <= NODE,
        "too much for a node"
    );
    node.resize(NODE, 0);
    for (index, offset) in offsets.iter().enumerate() {
        node[NODE - 2 * index - 2..][..2].copy_from_slice(&offset.to_be_bytes());
    }
    node
}

/// A disk with an Apple partition map in blocks of 2048 bytes, as `createinstallmedia` makes it.
pub fn apple_disk(volume: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 2048;
    let mut disk = b"ER\x08\x00".to_vec();
    let partitions = [
        ("Apple_partition_map", 1, 2),
        ("Apple_HFS", 4, volume.len().div_ceil(BLOCK)),
    ];
    for (index, (kind, start, count)) in partitions.into_iter().enumerate() {
        disk.resize((index + 1) * BLOCK, 0);
        disk.extend(big![0x504d_0000_u32, 2_u32, start as u32, count as u32]);
        disk.extend([0; 32]);
        disk.extend(kind.as_bytes());
    }
    disk.resize(4 * BLOCK, 0);
    disk.extend(volume);
    disk.resize(disk.len().next_multiple_of(BLOCK), 0);
    disk
}

/// A disk with a GUID partition table, as `SharedSupport.dmg` has it.
pub fn guid_disk(volume: &[u8]) -> Vec<u8> {
    let first = 40_u64;
    let last = first + volume.len().div_ceil(SECTOR) as u64 - 1;
    let mut disk = vec![0; SECTOR];
    disk.extend(b"EFI PART");
    disk.resize(SECTOR + 72, 0);
    disk.extend(2_u64.to_le_bytes());
    disk.extend(4_u32.to_le_bytes());
    disk.extend(128_u32.to_le_bytes());
    // The first entry is for something else, and the last two are empty.
    disk.resize(2 * SECTOR, 0);
    disk.extend([0x28; 32]);
    disk.resize(2 * SECTOR + 128, 0);
    disk.extend(b"\0SFH\0\0\xaa\x11\xaa\x11\0\x30\x65\x43\xec\xac");
    disk.extend([7; 16]);
    disk.extend(first.to_le_bytes());
    disk.extend(last.to_le_bytes());
    disk.resize(40 * SECTOR, 0);
    disk.extend(volume);
    disk.resize(disk.len().next_multiple_of(SECTOR), 0);
    disk
}

/// A disk image, whose sectors with nothing but zeros are not stored. A package has something else `before` it.
pub fn image(disk: &[u8], before: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut chunks = Vec::new();
    for (index, sectors) in disk.chunks(8 * SECTOR).enumerate() {
        let stored = sectors.iter().any(|byte| *byte != 0);
        let len = if stored { sectors.len() } else { 0 };
        chunks.push((
            u32::from(stored),
            8 * index,
            sectors.len() / SECTOR,
            data.len(),
            len,
        ));
        data.extend(&sectors[..len]);
    }
    chunks.push((u32::MAX, disk.len() / SECTOR, 0, data.len(), 0));
    image_of(&chunks, &data, before)
}

/// An image with a table of these chunks: the kind, the first sector and their number, and where and how long the data is.
pub fn image_of(
    chunks: &[(u32, usize, usize, usize, usize)],
    data: &[u8],
    before: &[u8],
) -> Vec<u8> {
    let mut table = b"mish".to_vec();
    table.resize(200, 0);
    table.extend(big![chunks.len() as u32]);
    for &(kind, sector, count, offset, len) in chunks {
        table.extend(big![
            kind,
            0_u32,
            sector as u64,
            count as u64,
            offset as u64,
            len as u64
        ]);
    }
    let mut list = plist::Dictionary::new();
    let mut partition = plist::Dictionary::new();
    partition.insert("Data".to_owned(), plist::Value::Data(table));
    let mut fork = plist::Dictionary::new();
    fork.insert(
        "blkx".to_owned(),
        vec![plist::Value::from(partition)].into(),
    );
    list.insert("resource-fork".to_owned(), fork.into());
    let mut xml = Vec::new();
    plist::Value::from(list).to_writer_xml(&mut xml).unwrap();

    let mut image = [before, data].concat();
    let at = image.len();
    image.extend(&xml);
    let mut trailer = b"koly".to_vec();
    trailer.resize(24, 0);
    trailer.extend(big![before.len() as u64]);
    trailer.resize(60, 0);
    trailer.extend(big![1_u32]);
    trailer.resize(216, 0);
    trailer.extend(big![at as u64, xml.len() as u64]);
    trailer.resize(512, 0);
    image.extend(trailer);
    image
}
