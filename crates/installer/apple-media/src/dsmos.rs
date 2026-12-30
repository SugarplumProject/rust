//! The key for Apple's encrypted programs.
//!
//! Finder, Dock and a few others have pages that the kernel of macOS decrypts with Blowfish. The user has to give the key. This crate
//! can check one, but does not have it.

use std::fmt;

use blowfish::Blowfish;
use zeroize::Zeroizing;

/// The key for Apple's encrypted programs, which was checked. It is wiped from memory when it is dropped.
#[derive(Clone)]
pub struct DsmosKey(Zeroizing<[u8; Self::LEN]>);

/// Why a text is not the key. None of these says anything about what is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// It is too short or too long.
    #[error("the key has {needed} characters, but this has {0}", needed = DsmosKey::LEN)]
    Length(usize),
    /// It has something other than printable ASCII characters.
    #[error("the key has only printable ASCII characters, but this has others")]
    Characters,
    /// It could be a key, but does not decrypt Apple's programs.
    #[error("this is not the key")]
    Wrong,
}

impl DsmosKey {
    /// How many characters it has.
    pub const LEN: usize = 64;

    /// Checks a key, which has nothing around it, such as a newline.
    ///
    /// Finder's first encrypted page has only zeros when it is decrypted. So the encrypted block that it starts with is what the right
    /// key makes of zeros, and knowing that does not give the key away. `mldr` of our Darling fork has the same check.
    ///
    /// # Errors
    ///
    /// Why it is not the key.
    pub fn new(text: &[u8]) -> Result<Self, KeyError> {
        /// The first encrypted block of Finder.
        const ENCRYPTED_ZEROS: [u32; 2] = [0x40cf_692e, 0xbc90_47a5];
        let key: &[u8; Self::LEN] = text.try_into().map_err(|_| KeyError::Length(text.len()))?;
        if !key.iter().all(|byte| matches!(byte, b' '..=b'~')) {
            return Err(KeyError::Characters);
        }
        if encrypt_zeros(key) != ENCRYPTED_ZEROS {
            return Err(KeyError::Wrong);
        }
        Ok(Self(Zeroizing::new(*key)))
    }

    /// The key, for writing it where Darling reads it. Don't log it.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

impl fmt::Debug for DsmosKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DsmosKey(…)")
    }
}

/// A block of zeros, encrypted with the key, as its two big-endian words.
///
/// Blowfish allows no more than 56 bytes, but mixes a key into 72, over and over until they are full. So a longer one works in the
/// same way. The constructor of `blowfish` refuses it, and the function that the crate has for bcrypt does not.
fn encrypt_zeros(key: &[u8; DsmosKey::LEN]) -> [u32; 2] {
    let mut cipher = Blowfish::bc_init_state();
    cipher.bc_expand_key(key);
    cipher.bc_encrypt([0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_key_is_used_as_in_darling() {
        // What mldr_blowfish_encrypt of our Darling fork makes of zeros with these keys.
        let counting = std::array::from_fn(|index| b'!' + index as u8);
        assert_eq!(encrypt_zeros(&counting), [0x4ae5_9357, 0x4de8_cf5b]);
        assert_eq!(encrypt_zeros(&[b'a'; 64]), [0x1139_79a6, 0x9cd0_4538]);
    }

    #[test]
    fn what_is_not_the_key_is_refused() {
        assert_eq!(DsmosKey::new(b"").unwrap_err(), KeyError::Length(0));
        assert_eq!(
            DsmosKey::new(&[b'a'; 65]).unwrap_err(),
            KeyError::Length(65)
        );
        for byte in [b'\n', 0x7f, 0x80] {
            assert_eq!(
                DsmosKey::new(&[byte; 64]).unwrap_err(),
                KeyError::Characters
            );
        }
        assert_eq!(DsmosKey::new(&[b'a'; 64]).unwrap_err(), KeyError::Wrong);
    }

    #[test]
    fn debug_does_not_show_the_key() {
        assert_eq!(
            format!("{:?}", DsmosKey(Zeroizing::new([b'a'; 64]))),
            "DsmosKey(…)"
        );
    }
}
