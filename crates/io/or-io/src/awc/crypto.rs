//! The XXTEA variant an obfuscated `.awc` is scrambled with.

use crate::container::rpf::crypto::AWC_KEY_WORDS;

/// The key an obfuscated `.awc` is scrambled with, as four 32-bit words.
///
/// ⚠ **Zero when the key set has none.** `or_io::container::rpf::crypto`'s
/// fingerprint scan recovers it from both editions' executables, but a cache
/// an older build wrote in AES-only mode carries none, and
/// `AwcKey::is_usable` is what a caller asks before offering to open one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AwcKey(pub [u32; AWC_KEY_WORDS]);

impl AwcKey {
    pub fn is_usable(self) -> bool {
        self.0.iter().any(|w| *w != 0)
    }
}

impl From<[u32; AWC_KEY_WORDS]> for AwcKey {
    fn from(words: [u32; AWC_KEY_WORDS]) -> Self {
        Self(words)
    }
}

/// XXTEA's magic constant.
const DELTA: u32 = 0x9E37_79B9;

/// The constant Rockstar added to stock XXTEA's `MX` macro. It is the whole
/// difference between this and the reference cipher, and getting it wrong
/// produces plausible-looking noise rather than an error.
const RS_TWEAK: u32 = 0x7B3A_207F;

fn rounds(n: usize) -> u32 {
    6 + 52 / n as u32
}

/// Decrypt in place. Operates on whole 32-bit words, so a trailing partial
/// word is left untouched — the caller decides whether that is a refusal.
pub fn decrypt(key: AwcKey, data: &mut [u8]) {
    let n = data.len() / 4;
    if n < 2 {
        return;
    }
    let mut v: Vec<u32> = (0..n)
        .map(|i| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap()))
        .collect();

    let key = key.0;
    let mut sum = DELTA.wrapping_mul(rounds(n));
    let mut y = v[0];
    while sum != 0 {
        let e = (sum >> 2) & 3;
        for p in (0..n).rev() {
            let z = v[if p > 0 { p - 1 } else { n - 1 }];
            let mx = ((z >> 5) ^ (y << 2)).wrapping_add((y >> 3) ^ (z << 4))
                ^ (sum ^ y).wrapping_add(key[(p & 3) ^ e as usize] ^ z ^ RS_TWEAK);
            v[p] = v[p].wrapping_sub(mx);
            y = v[p];
        }
        sum = sum.wrapping_sub(DELTA);
    }

    for (i, word) in v.iter().enumerate() {
        data[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
}

/// Encrypt in place, the exact inverse of [`decrypt`].
pub fn encrypt(key: AwcKey, data: &mut [u8]) {
    let n = data.len() / 4;
    if n < 2 {
        return;
    }
    let mut v: Vec<u32> = (0..n)
        .map(|i| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap()))
        .collect();

    let key = key.0;
    let mut sum: u32 = 0;
    let mut z = v[n - 1];
    for _ in 0..rounds(n) {
        sum = sum.wrapping_add(DELTA);
        let e = (sum >> 2) & 3;
        for p in 0..n {
            let y = v[(p + 1) % n];
            let mx = ((z >> 5) ^ (y << 2)).wrapping_add((y >> 3) ^ (z << 4))
                ^ (sum ^ y).wrapping_add(key[(p & 3) ^ e as usize] ^ z ^ RS_TWEAK);
            v[p] = v[p].wrapping_add(mx);
            z = v[p];
        }
    }

    for (i, word) in v.iter().enumerate() {
        data[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_key() -> AwcKey {
        AwcKey([0x1234_5678, 0x9ABC_DEF0, 0x0F1E_2D3C, 0xDEAD_BEEF])
    }

    /// ⚠ The Rockstar tweak is what separates this from stock XXTEA. Without
    /// a test, a stock implementation would round-trip perfectly against
    /// itself and decode every real file to noise.
    #[test]
    fn the_rockstar_tweak_is_load_bearing() {
        assert_eq!(RS_TWEAK, 0x7B3A_207F);
        let plain: Vec<u8> = (0..64).collect();

        let mut with = plain.clone();
        encrypt(a_key(), &mut with);

        // The tweak folds into the key word, so keying with `k ^ tweak`
        // reproduces stock XXTEA's schedule exactly. If the two agreed, the
        // constant would be doing nothing.
        let stock_equivalent = AwcKey(a_key().0.map(|w| w ^ RS_TWEAK));
        let mut without = plain.clone();
        encrypt(stock_equivalent, &mut without);
        assert_ne!(with, without);
    }
}
