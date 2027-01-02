//! Mach-O files, as far as writing Apple's needs them.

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

#[cfg(test)]
mod tests {
    use super::*;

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
