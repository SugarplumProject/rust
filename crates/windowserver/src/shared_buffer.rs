//! One shared buffer: memory that the server makes, the render server draws a window into, and the server copies frames
//! out of.
//!
//! The render server is not trusted with it. The memory has a fixed size, so that it cannot be taken away under a copy, and the server
//! never makes a reference to it, because the other can write at any time. What the server reads can be any bytes, so it only
//! ever copies them to memory of its own.

use std::io;
use std::os::fd::OwnedFd;

use memmap2::{MmapOptions, MmapRaw};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, ftruncate, memfd_create};

/// A read-only mapping of a buffer.
pub struct SharedBuffer {
    memory: MmapRaw,
}

impl SharedBuffer {
    /// Make a buffer of `bytes` zero bytes. The descriptor is for the render server, and the mapping does not need it.
    pub fn make(bytes: usize) -> io::Result<(Self, OwnedFd)> {
        let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        let file = memfd_create("sugarplum-window", flags)?;
        ftruncate(&file, bytes as u64)?;
        // The last one keeps the render server from adding seals, such as one that stops its own later writes.
        fcntl_add_seals(&file, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)?;
        let memory = MmapOptions::new().len(bytes).map_raw_read_only(&file)?;
        Ok((Self { memory }, file))
    }

    /// Fill `target` with the bytes from `at` on. Returns whether the buffer has them all; nothing is copied otherwise.
    #[must_use]
    pub fn copy_to(&self, at: usize, target: &mut [u8]) -> bool {
        let end = at.checked_add(target.len());
        if end.is_none_or(|end| end > self.memory.len()) {
            return false;
        }
        // SAFETY: `at` is not past the end of the mapping.
        let source = unsafe { self.memory.as_ptr().add(at) };
        // SAFETY: the mapping has `target.len()` bytes from `source` on. They can all be read, because the file is as long as
        // the mapping and its seals keep anyone from shrinking it. `target` is borrowed for this alone and is not shared
        // memory, so the two do not overlap. The render server can write to the source during the copy. Then `target` gets a mix
        // of old and new pixels, which only show in that window: no byte is looked at here, and any byte is a valid `u8`.
        unsafe { source.copy_to_nonoverlapping(target.as_mut_ptr(), target.len()) };
        true
    }
}

#[cfg(test)]
mod tests {
    use rustix::fs::{fcntl_get_seals, fstat};
    use rustix::io::Errno;

    use super::*;

    #[test]
    fn a_buffer_shows_what_is_written_to_its_descriptor_and_nothing_outside_it() {
        let (buffer, file) = SharedBuffer::make(6000).unwrap();
        let mut copy = [9; 4];
        assert!(buffer.copy_to(5996, &mut copy));
        assert_eq!(copy, [0; 4], "it starts empty");
        assert_eq!(rustix::io::pwrite(&file, &[1, 2, 3, 4], 5996), Ok(4));
        // The mapping does not need the descriptor.
        drop(file);
        assert!(buffer.copy_to(5996, &mut copy));
        assert_eq!(copy, [1, 2, 3, 4]);
        for outside in [5997, 6000, usize::MAX] {
            let mut copy = [9; 4];
            assert!(!buffer.copy_to(outside, &mut copy));
            assert_eq!(copy, [9; 4]);
        }
    }

    #[test]
    fn nobody_can_change_the_size_of_a_buffer_or_its_seals() {
        let (_buffer, file) = SharedBuffer::make(6000).unwrap();
        for size in [0, 5999, 6001] {
            assert_eq!(ftruncate(&file, size), Err(Errno::PERM));
        }
        assert_eq!(fstat(&file).unwrap().st_size, 6000);
        let more = fcntl_add_seals(&file, SealFlags::WRITE);
        assert_eq!(more, Err(Errno::PERM));
        let seals = SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL;
        assert_eq!(fcntl_get_seals(&file), Ok(seals));
    }

    #[test]
    fn a_buffer_of_a_size_that_no_file_has_is_an_error() {
        assert!(SharedBuffer::make(usize::MAX).is_err());
    }
}
