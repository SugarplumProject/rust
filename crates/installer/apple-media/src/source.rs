//! Reading at a position, which the layers of an installer are stacked on.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Arc;

/// Something of a fixed size that several threads can read at any position.
pub trait ReadAt: Send + Sync {
    /// How many bytes it has.
    fn size(&self) -> u64;

    /// Fills `buffer` with the bytes from `offset` on.
    ///
    /// # Errors
    ///
    /// [`UnexpectedEof`](io::ErrorKind::UnexpectedEof) if they go beyond the end, or what the system says.
    fn read_exact_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<()>;
}

impl ReadAt for Vec<u8> {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_exact_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        let bytes = usize::try_from(offset)
            .ok()
            .and_then(|start| self.get(start..start.checked_add(buffer.len())?));
        buffer.copy_from_slice(bytes.ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }
}

/// A layer, as the next one holds it.
pub(crate) type Source = Arc<dyn ReadAt>;

/// A file or a block device.
struct FileSource {
    file: File,
    size: u64,
}

impl ReadAt for FileSource {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_exact_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        self.file.read_exact_at(buffer, offset)
    }
}

/// Opens a file or a block device for reading.
pub(crate) fn open_file(path: &Path) -> io::Result<Source> {
    from_file(File::open(path)?)
}

/// A file or a block device that is open.
pub(crate) fn from_file(mut file: File) -> io::Result<Source> {
    if file.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "it is a folder",
        ));
    }
    // The metadata of a block device has no size.
    let size = file.seek(SeekFrom::End(0))?;
    Ok(Arc::new(FileSource { file, size }))
}

/// `N` bytes at `offset`.
pub(crate) fn read_array<const N: usize>(source: &dyn ReadAt, offset: u64) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    source.read_exact_at(offset, &mut bytes)?;
    Ok(bytes)
}

/// Where the bytes of a [`Piece`] are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Content {
    /// At this offset of the layer below.
    At(u64),
    /// Nowhere: they are zeros.
    Zeros,
}

/// A run of bytes of an [`Extents`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    /// Its position in the whole.
    pub(crate) start: u64,
    pub(crate) len: u64,
    pub(crate) content: Content,
}

/// Why pieces make no [`Extents`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum BadPieces {
    #[error("a part of it is beyond the end of the file, which may not be complete")]
    BeyondTheEnd,
    #[error("two parts of it overlap")]
    Overlap,
}

/// A layer whose bytes are in several places of the one below.
pub(crate) struct Extents {
    source: Source,
    /// In order, without empty ones and without overlaps, but there can be gaps.
    pieces: Vec<Piece>,
    size: u64,
}

impl Extents {
    pub(crate) fn new(
        source: Source,
        mut pieces: Vec<Piece>,
        size: u64,
    ) -> Result<Self, BadPieces> {
        pieces.retain(|piece| piece.len > 0);
        pieces.sort_unstable_by_key(|piece| piece.start);
        let mut end = 0;
        for piece in &pieces {
            if piece.start < end {
                return Err(BadPieces::Overlap);
            }
            end = piece
                .start
                .checked_add(piece.len)
                .ok_or(BadPieces::BeyondTheEnd)?;
            if let Content::At(offset) = piece.content
                && offset
                    .checked_add(piece.len)
                    .is_none_or(|end| end > source.size())
            {
                return Err(BadPieces::BeyondTheEnd);
            }
        }
        Ok(Self {
            source,
            pieces,
            size,
        })
    }
}

impl ReadAt for Extents {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_exact_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        if offset
            .checked_add(buffer.len() as u64)
            .is_none_or(|end| end > self.size)
        {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut rest = buffer;
        let mut at = offset;
        while !rest.is_empty() {
            let after = self.pieces.partition_point(|piece| piece.start <= at);
            let piece = after.checked_sub(1).map(|index| self.pieces[index]);
            let (piece, inside) = piece
                .map(|piece| (piece, at - piece.start))
                .filter(|(piece, inside)| *inside < piece.len)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the installer does not say what is there",
                    )
                })?;
            let len = usize::try_from(piece.len - inside)
                .unwrap_or(usize::MAX)
                .min(rest.len());
            let (part, others) = rest.split_at_mut(len);
            match piece.content {
                Content::At(start) => self.source.read_exact_at(start + inside, part)?,
                Content::Zeros => part.fill(0),
            }
            rest = others;
            at += len as u64;
        }
        Ok(())
    }
}

/// The `len` bytes of a layer from `offset` on.
pub(crate) fn slice(source: &Source, offset: u64, len: u64) -> Result<Source, BadPieces> {
    let piece = Piece {
        start: 0,
        len,
        content: Content::At(offset),
    };
    Ok(Arc::new(Extents::new(
        Arc::clone(source),
        vec![piece],
        len,
    )?))
}

/// A position in a layer, for what reads a stream.
#[derive(Clone)]
pub(crate) struct Cursor {
    source: Source,
    at: u64,
}

impl Cursor {
    pub(crate) const fn new(source: Source) -> Self {
        Self { source, at: 0 }
    }
}

impl Read for Cursor {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left =
            usize::try_from(self.source.size().saturating_sub(self.at)).unwrap_or(usize::MAX);
        let len = buffer.len().min(left);
        if len == 0 {
            // It can be beyond the end.
            return Ok(0);
        }
        self.source.read_exact_at(self.at, &mut buffer[..len])?;
        self.at += len as u64;
        Ok(len)
    }
}

impl Seek for Cursor {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.source.size().checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters() -> Source {
        Arc::new((b'a'..=b'z').collect::<Vec<u8>>())
    }

    #[test]
    fn extents_join_pieces_and_zeros() {
        let pieces = vec![
            Piece {
                start: 5,
                len: 3,
                content: Content::At(0),
            },
            Piece {
                start: 0,
                len: 3,
                content: Content::At(23),
            },
            Piece {
                start: 3,
                len: 2,
                content: Content::Zeros,
            },
        ];
        let extents = Extents::new(letters(), pieces, 8).unwrap();
        assert_eq!(&read_array::<8>(&extents, 0).unwrap(), b"xyz\0\0abc");
        assert_eq!(&read_array::<4>(&extents, 2).unwrap(), b"z\0\0a");
        assert_eq!(
            read_array::<2>(&extents, 7).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            read_array::<2>(&extents, u64::MAX).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn a_gap_can_not_be_read() {
        let pieces = vec![Piece {
            start: 4,
            len: 4,
            content: Content::At(0),
        }];
        let extents = Extents::new(letters(), pieces, 12).unwrap();
        assert!(read_array::<4>(&extents, 4).is_ok());
        for offset in [0, 6] {
            assert_eq!(
                read_array::<4>(&extents, offset).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn bad_pieces_are_refused() {
        let error = |pieces| Extents::new(letters(), pieces, 26).err();
        let piece = |start, len, offset| Piece {
            start,
            len,
            content: Content::At(offset),
        };
        assert_eq!(
            error(vec![piece(0, 4, 0), piece(3, 1, 0)]),
            Some(BadPieces::Overlap)
        );
        assert_eq!(error(vec![piece(0, 4, 23)]), Some(BadPieces::BeyondTheEnd));
        assert_eq!(
            error(vec![piece(0, 4, u64::MAX)]),
            Some(BadPieces::BeyondTheEnd)
        );
        assert_eq!(
            error(vec![piece(u64::MAX, 4, 0)]),
            Some(BadPieces::BeyondTheEnd)
        );
    }

    #[test]
    fn a_cursor_reads_to_the_end() {
        let mut cursor = Cursor::new(slice(&letters(), 20, 6).unwrap());
        cursor.seek(SeekFrom::End(-4)).unwrap();
        let mut rest = String::new();
        cursor.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "wxyz");
        assert!(cursor.seek(SeekFrom::Current(-7)).is_err());
        cursor.seek(SeekFrom::Start(100)).unwrap();
        assert_eq!(cursor.read(&mut [0; 4]).unwrap(), 0);
    }
}
