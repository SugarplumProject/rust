//! Making a software update.

use std::io::{Cursor, Write};

use pbzx::writer::PbzxWriter;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The size of the chunks of a made-up payload.
pub const CHUNK: usize = 512;

/// An entry of an Apple Archive.
#[derive(Clone, Debug)]
pub struct Item {
    kind: u8,
    path: Vec<u8>,
    link: Option<Vec<u8>>,
    /// The key and the size that a blob says it has, and its bytes.
    blobs: Vec<([u8; 3], u64, Vec<u8>)>,
}

impl Item {
    pub fn new(kind: u8, path: impl AsRef<[u8]>) -> Self {
        Self {
            kind,
            path: path.as_ref().to_vec(),
            link: None,
            blobs: Vec::new(),
        }
    }

    pub fn folder(path: &str) -> Self {
        Self::new(b'D', path)
    }

    pub fn file(path: &str, contents: impl AsRef<[u8]>) -> Self {
        let contents = contents.as_ref();
        Self::new(b'F', path).blob(*b"DAT", contents.len() as u64, contents)
    }

    pub fn link(path: &str, target: impl AsRef<[u8]>) -> Self {
        Self {
            link: Some(target.as_ref().to_vec()),
            ..Self::new(b'L', path)
        }
    }

    pub fn blob(mut self, key: [u8; 3], len: u64, bytes: &[u8]) -> Self {
        self.blobs.push((key, len, bytes.to_vec()));
        self
    }

    fn encode(&self) -> Vec<u8> {
        let mut fields = [b"TYP1".as_slice(), &[self.kind]].concat();
        let mut text = |key: &[u8], text: &[u8]| {
            fields.extend(key);
            fields.extend((text.len() as u16).to_le_bytes());
            fields.extend(text);
        };
        text(b"PATP", &self.path);
        if let Some(link) = &self.link {
            text(b"LNKP", link);
        }
        fields.extend(b"MOD2\xed\x01");
        for (key, len, _) in &self.blobs {
            fields.extend(key);
            fields.push(b'C');
            fields.extend(len.to_le_bytes());
        }
        let mut entry = b"YAA1".to_vec();
        entry.extend((fields.len() as u16 + 6).to_le_bytes());
        entry.extend(fields);
        self.blobs
            .iter()
            .for_each(|(.., bytes)| entry.extend(bytes));
        entry
    }
}

/// A payload with these entries. As in Apple's, a chunk that would not get smaller is stored.
pub fn payload(items: &[Item]) -> Vec<u8> {
    let archive: Vec<u8> = items.iter().flat_map(Item::encode).collect();
    let mut payload = b"pbzx".to_vec();
    payload.extend((CHUNK as u64).to_be_bytes());
    for chunk in archive.chunks(CHUNK) {
        let mut writer = PbzxWriter::new(Vec::new());
        writer.write_cpio(chunk).unwrap();
        let packed = &writer.finish().unwrap()[12 + 16..];
        let packed = if packed.len() < chunk.len() {
            packed
        } else {
            chunk
        };
        payload.extend(chunk_header(chunk.len() as u64, packed.len() as u64));
        payload.extend(packed);
    }
    payload
}

/// What is in front of a chunk.
pub fn chunk_header(unpacked: u64, packed: u64) -> Vec<u8> {
    [unpacked, packed].map(u64::to_be_bytes).concat()
}

/// A software update for a version of macOS. Every second payload is compressed once more, which one of Apple's is too.
pub fn update(version: &str, build: &str, payloads: &[Vec<u8>]) -> Vec<u8> {
    let info = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>MobileAssetProperties</key><dict>\
         <key>Build</key><string>{build}</string><key>OSVersion</key><string>{version}</string></dict></dict></plist>"
    );
    let mut files = vec![("Info.plist".to_owned(), info.into_bytes())];
    for (index, payload) in payloads.iter().enumerate() {
        let path = format!("AssetData/payloadv2/payload.{index:03}");
        files.push((format!("{path}.ecc"), b"not for us".to_vec()));
        files.push((path, payload.clone()));
    }
    zip(&files)
}

pub fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (index, (path, contents)) in files.iter().enumerate() {
        let method = if index % 4 == 0 {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        let options = SimpleFileOptions::default().compression_method(method);
        zip.start_file(path, options).unwrap();
        zip.write_all(contents).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
