//! Mach-O files, as far as writing Apple's needs them.

use crate::error::{Error, Result};

mod raw;

const PART: &str = "a library";

/// Has a library load another one than the one that it was linked with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DependencyChange<'a> {
    /// The install name of the library that it was linked with.
    pub from: &'a str,
    /// The one that it loads instead. There has to be room for it, which there always is if it is no longer.
    pub to: &'a str,
}

/// Whether a file that starts with these bytes is a program or library, which can be run. The others of Apple's files can't.
pub(crate) const fn is_mach_o(magic: [u8; 4]) -> bool {
    // One architecture with 32 or 64 bits, and several with offsets of 32 or 64 bits.
    matches!(
        u32::from_be_bytes(magic),
        0xfeed_face | 0xfeed_facf | 0xcafe_babe | 0xcafe_babf
    ) || matches!(
        u32::from_le_bytes(magic),
        0xfeed_face | 0xfeed_facf | 0xcafe_babe | 0xcafe_babf
    )
}

/// Changes which library a 64-bit Mach-O file loads. The bytes are those that `install_name_tool -change` writes: the command gets
/// as short as its name allows, the ones after it move up, and zeros fill what is left. The signature is not made anew.
pub(crate) fn change_dependency(file: &mut [u8], change: DependencyChange<'_>) -> Result<()> {
    let cut_off = || Error::damaged(PART, "its load commands are cut off");
    let header = raw::decode_header(file)
        .ok_or_else(|| Error::unsupported(PART, "no 64-bit Mach-O header"))?;
    let commands = file
        .get(raw::HEADER_LEN..)
        .and_then(|rest| rest.get(..header.commands_len))
        .ok_or_else(cut_off)?;

    let mut changed = Vec::with_capacity(commands.len());
    let mut found = false;
    let mut rest = commands;
    for _ in 0..header.command_count {
        let command = rest
            .split_off(..raw::command_len(rest).ok_or_else(cut_off)?)
            .ok_or_else(cut_off)?;
        if raw::dependency(command) == Some(change.from.as_bytes()) {
            found = true;
            changed.extend(raw::with_dependency(command, change.to).ok_or_else(cut_off)?);
        } else {
            changed.extend(command);
        }
    }
    if !found {
        return Err(Error::damaged(
            PART,
            format!("it does not load {}", change.from),
        ));
    }
    if changed.len() > header.commands_len {
        return Err(Error::unsupported(PART, "no room for a longer name"));
    }
    raw::set_commands_len(file, changed.len()).ok_or_else(cut_off)?;
    changed.resize(header.commands_len, 0);
    file[raw::HEADER_LEN..][..header.commands_len].copy_from_slice(&changed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command with a name, as `LC_ID_DYLIB` (0xd) and `LC_LOAD_DYLIB` (0xc) have it.
    fn named(kind: u32, name: &str) -> Vec<u8> {
        let len = (24 + name.len() + 1).next_multiple_of(8);
        let mut command: Vec<u8> = [kind, len as u32, 24, 2, 0x10000, 0x10000]
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect();
        command.extend(name.as_bytes());
        command.resize(len, 0);
        command
    }

    fn library(commands: &[Vec<u8>]) -> Vec<u8> {
        let len: usize = commands.iter().map(Vec::len).sum();
        let words = [
            0xfeed_facf_u32,
            0x0100_0007,
            3,
            6,
            commands.len() as u32,
            len as u32,
            0,
            0,
        ];
        let mut file: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        file.extend(commands.concat());
        file
    }

    #[test]
    fn the_commands_after_a_shorter_name_move_up() {
        let (id, old, new) = (
            named(0xd, "/lib/deep/er/liba.dylib"),
            named(0xc, "/lib/deep/er/liba.dylib"),
            named(0xc, "/lib/a"),
        );
        let last = named(0xc, "/usr/lib/libSystem.B.dylib");
        let mut file = library(&[id.clone(), old, last.clone()]);
        let len = file.len();
        change_dependency(
            &mut file,
            DependencyChange {
                from: "/lib/deep/er/liba.dylib",
                to: "/lib/a",
            },
        )
        .unwrap();
        let mut expected = library(&[id, new, last]);
        assert!(expected.len() < len);
        expected.resize(len, 0);
        assert_eq!(file, expected);
    }

    #[test]
    fn what_can_not_be_changed_is_an_error() {
        let change = DependencyChange {
            from: "/lib/a",
            to: "/lib/b",
        };
        let good = library(&[named(0xc, "/lib/a")]);
        assert!(change_dependency(&mut good.clone(), change).is_ok());
        for len in 0..good.len() {
            assert!(
                change_dependency(&mut good[..len].to_vec(), change).is_err(),
                "{len} bytes"
            );
        }
        assert!(change_dependency(&mut library(&[named(0xc, "/lib/c")]), change).is_err());
        assert!(
            change_dependency(
                &mut good.clone(),
                DependencyChange {
                    to: "/a/much/longer/name",
                    ..change
                }
            )
            .is_err()
        );
        for (at, value) in [
            (20, u32::MAX),
            (16, u32::MAX),
            (36, 0),
            (36, u32::MAX),
            (40, 4),
            (40, u32::MAX),
        ] {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert!(
                change_dependency(&mut bad, change).is_err(),
                "{value:#x} at {at}"
            );
        }
    }

    #[test]
    fn only_programs_and_libraries_can_be_run() {
        for magic in [
            *b"\xcf\xfa\xed\xfe",
            *b"\xce\xfa\xed\xfe",
            *b"\xca\xfe\xba\xbe",
            *b"\xca\xfe\xba\xbf",
            *b"\xfe\xed\xfa\xcf",
        ] {
            assert!(is_mach_o(magic));
        }
        assert!(!is_mach_o(*b"#!/b") && !is_mach_o([0; 4]));
    }
}
