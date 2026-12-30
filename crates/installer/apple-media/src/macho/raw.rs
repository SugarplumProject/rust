//! The bytes of a 64-bit little-endian Mach-O file.

use zerocopy::byteorder::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned};

const MAGIC_64: u32 = 0xfeed_facf;
const LC_LOAD_DYLIB: u32 = 0xc;

#[derive(FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned)]
#[repr(C)]
struct RawHeader {
    magic: U32,
    _cpu_and_file_type: [u8; 12],
    command_count: U32,
    commands_len: U32,
    _flags_and_reserved: [u8; 8],
}

/// A command that names a library.
#[derive(Clone, Copy, FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned)]
#[repr(C)]
struct RawDylibCommand {
    kind: U32,
    len: U32,
    name_offset: U32,
    _timestamp_and_versions: [u8; 12],
}

/// Where the load commands start.
pub(super) const HEADER_LEN: usize = size_of::<RawHeader>();

const COMMAND_LEN: usize = size_of::<RawDylibCommand>();

const _: () = assert!(HEADER_LEN == 32 && COMMAND_LEN == 24);

/// How many load commands there are, and how many bytes they take.
#[derive(Clone, Copy, Debug)]
pub(super) struct Commands {
    pub(super) command_count: u32,
    pub(super) commands_len: usize,
}

/// `None` if the file does not start with a 64-bit little-endian header.
pub(super) fn decode_header(file: &[u8]) -> Option<Commands> {
    let (raw, _) = RawHeader::ref_from_prefix(file)
        .ok()
        .filter(|(raw, _)| raw.magic == MAGIC_64)?;
    Some(Commands {
        command_count: raw.command_count.get(),
        commands_len: raw.commands_len.get().try_into().ok()?,
    })
}

pub(super) fn set_commands_len(file: &mut [u8], len: usize) -> Option<()> {
    RawHeader::mut_from_prefix(file).ok()?.0.commands_len = u32::try_from(len).ok()?.into();
    Some(())
}

/// The length of the first command, or `None` if it can't be one.
pub(super) fn command_len(commands: &[u8]) -> Option<usize> {
    let ([_, len], _) = <[U32; 2]>::ref_from_prefix(commands).ok()?;
    usize::try_from(len.get())
        .ok()
        .filter(|len| *len >= size_of::<[U32; 2]>())
}

/// The library that a command loads, or `None` if it is another command.
pub(super) fn dependency(command: &[u8]) -> Option<&[u8]> {
    let (raw, _) = RawDylibCommand::ref_from_prefix(command)
        .ok()
        .filter(|(raw, _)| raw.kind == LC_LOAD_DYLIB)?;
    command
        .get(usize::try_from(raw.name_offset.get()).ok()?..)?
        .split(|byte| *byte == 0)
        .next()
}

/// The same command with another library, as short as it can be.
pub(super) fn with_dependency(command: &[u8], name: &str) -> Option<Vec<u8>> {
    let len = (COMMAND_LEN + name.len() + 1).next_multiple_of(8);
    let mut raw = *RawDylibCommand::ref_from_prefix(command).ok()?.0;
    raw.len = u32::try_from(len).ok()?.into();
    raw.name_offset = u32::try_from(COMMAND_LEN).ok()?.into();
    let mut changed = raw.as_bytes().to_vec();
    changed.extend(name.as_bytes());
    changed.resize(len, 0);
    Some(changed)
}
