//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/HashCode.kt

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

/// A deterministic 160-bit content hash (SHA-1), stable across processes and platforms.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HashCode([u8; HashCode::ARRAY_LEN]);

impl HashCode {
    pub const ARRAY_LEN: usize = 20;

    pub fn compute(input: &str) -> HashCode {
        HashCode::compute_with(|hasher| hasher.update(input.as_bytes()))
    }

    pub fn compute_with(computation: impl FnOnce(&mut HashCodeWriter)) -> HashCode {
        let mut writer = HashCodeWriter::new();
        computation(&mut writer);
        writer.finish()
    }

    pub fn of_file(path: &Path) -> io::Result<HashCode> {
        let mut writer = HashCodeWriter::new();
        io::copy(&mut File::open(path)?, &mut writer)?;
        Ok(writer.finish())
    }

    pub fn mix(hash1: HashCode, hash2: HashCode) -> HashCode {
        HashCode::compute_with(|hasher| {
            hasher.update(&hash1.0);
            hasher.update(&hash2.0);
        })
    }

    pub fn from_byte_array(bytes: &[u8]) -> Option<HashCode> {
        bytes.try_into().ok().map(HashCode)
    }

    pub fn from_hex_string(hex: &str) -> Option<HashCode> {
        let hex = hex.as_bytes();
        if hex.len() != HashCode::ARRAY_LEN * 2 {
            return None;
        }
        let mut bytes = [0; HashCode::ARRAY_LEN];
        for (byte, digits) in bytes.iter_mut().zip(hex.as_chunks::<2>().0) {
            *byte = hex_digit(digits[0])? << 4 | hex_digit(digits[1])?;
        }
        Some(HashCode(bytes))
    }

    pub fn to_byte_array(self) -> [u8; HashCode::ARRAY_LEN] {
        self.0
    }

    pub fn as_bytes(&self) -> &[u8; HashCode::ARRAY_LEN] {
        &self.0
    }
}

fn hex_digit(digit: u8) -> Option<u8> {
    (digit as char).to_digit(16).map(|value| value as u8)
}

impl fmt::Display for HashCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for HashCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HashCode({self})")
    }
}

/// Incrementally feeds bytes into a [`HashCode`]. Writing never fails.
#[derive(Debug, Clone)]
pub struct HashCodeWriter {
    sha1: Sha1,
}

impl HashCodeWriter {
    fn new() -> HashCodeWriter {
        HashCodeWriter { sha1: Sha1::new() }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.sha1.write(bytes);
    }

    fn finish(self) -> HashCode {
        HashCode(self.sha1.finish())
    }
}

impl Write for HashCodeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const SHA1_BLOCK_LEN: usize = 64;

/// SHA-1, as used by the `MessageDigest` of the original implementation.
#[derive(Debug, Clone)]
struct Sha1 {
    state: [u32; 5],
    block: [u8; SHA1_BLOCK_LEN],
    block_len: usize,
    length: u64,
}

impl Sha1 {
    fn new() -> Sha1 {
        Sha1 {
            state: [
                0x6745_2301,
                0xefcd_ab89,
                0x98ba_dcfe,
                0x1032_5476,
                0xc3d2_e1f0,
            ],
            block: [0; SHA1_BLOCK_LEN],
            block_len: 0,
            length: 0,
        }
    }

    fn compress(state: &mut [u32; 5], block: &[u8; SHA1_BLOCK_LEN]) {
        let mut w = [0u32; 80];
        for (word, bytes) in w.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = *state;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5a82_7999),
                20..40 => (b ^ c ^ d, 0x6ed9_eba1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = next;
        }
        for (state, value) in state.iter_mut().zip([a, b, c, d, e]) {
            *state = state.wrapping_add(value);
        }
    }

    fn write(&mut self, mut bytes: &[u8]) {
        self.length += bytes.len() as u64;
        if self.block_len > 0 {
            let fill = (SHA1_BLOCK_LEN - self.block_len).min(bytes.len());
            self.block[self.block_len..self.block_len + fill].copy_from_slice(&bytes[..fill]);
            self.block_len += fill;
            bytes = &bytes[fill..];
            if self.block_len < SHA1_BLOCK_LEN {
                return;
            }
            Sha1::compress(&mut self.state, &self.block);
            self.block_len = 0;
        }
        let mut blocks = bytes.chunks_exact(SHA1_BLOCK_LEN);
        for block in &mut blocks {
            Sha1::compress(
                &mut self.state,
                block.try_into().expect("invariant: a full block"),
            );
        }
        let rest = blocks.remainder();
        self.block[..rest.len()].copy_from_slice(rest);
        self.block_len = rest.len();
    }

    fn finish(mut self) -> [u8; HashCode::ARRAY_LEN] {
        let bit_length = self.length.wrapping_mul(8);
        let padding_len =
            (SHA1_BLOCK_LEN + 56 - (self.block_len + 1) % SHA1_BLOCK_LEN) % SHA1_BLOCK_LEN;
        let mut padding = vec![0u8; 1 + padding_len];
        padding[0] = 0x80;
        self.write(&padding);
        self.write(&bit_length.to_be_bytes());
        debug_assert_eq!(self.block_len, 0);

        let mut result = [0; HashCode::ARRAY_LEN];
        for (bytes, word) in result.chunks_exact_mut(4).zip(self.state) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        result
    }
}

pub trait HashCodeDataOutputExt: Write {
    fn write_hash_code(&mut self, hash: &HashCode) -> io::Result<()> {
        self.write_all(&hash.0)
    }

    fn write_hash_code_nullable(&mut self, hash: Option<&HashCode>) -> io::Result<()> {
        match hash {
            None => self.write_all(&[0]),
            Some(hash) => {
                self.write_all(&[1])?;
                self.write_hash_code(hash)
            }
        }
    }
}

impl<W: Write + ?Sized> HashCodeDataOutputExt for W {}

pub trait HashCodeDataInputExt: Read {
    fn read_hash_code(&mut self) -> io::Result<HashCode> {
        let mut bytes = [0; HashCode::ARRAY_LEN];
        self.read_exact(&mut bytes)?;
        Ok(HashCode(bytes))
    }

    fn read_hash_code_nullable(&mut self) -> io::Result<Option<HashCode>> {
        let mut present = [0];
        self.read_exact(&mut present)?;
        if present[0] != 0 {
            self.read_hash_code().map(Some)
        } else {
            Ok(None)
        }
    }
}

impl<R: Read + ?Sized> HashCodeDataInputExt for R {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_reference_vectors() {
        assert_eq!(
            HashCode::compute("").to_string(),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            HashCode::compute("abc").to_string(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            HashCode::compute("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")
                .to_string(),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            HashCode::compute(&"a".repeat(1_000_000)).to_string(),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }

    #[test]
    fn incremental_writes_match_one_shot() {
        let text = "fn main() { println!(\"hello, world\"); }";
        let incremental = HashCode::compute_with(|hasher| {
            for chunk in text.as_bytes().chunks(3) {
                hasher.update(chunk);
            }
        });
        assert_eq!(incremental, HashCode::compute(text));
        assert_ne!(HashCode::compute(text), HashCode::compute("fn main() {}"));
    }

    #[test]
    fn hex_and_bytes_round_trip() {
        let hash = HashCode::compute("rover");
        assert_eq!(HashCode::from_hex_string(&hash.to_string()), Some(hash));
        assert_eq!(HashCode::from_byte_array(&hash.to_byte_array()), Some(hash));
        assert_eq!(HashCode::from_byte_array(&[0; 16]), None);
        assert_eq!(HashCode::from_hex_string("zz"), None);
        assert_ne!(HashCode::mix(hash, hash), hash);
    }

    #[test]
    fn binary_read_write() {
        let hash = HashCode::compute("rover");
        let mut buffer = Vec::new();
        buffer.write_hash_code(&hash).unwrap();
        buffer.write_hash_code_nullable(None).unwrap();
        buffer.write_hash_code_nullable(Some(&hash)).unwrap();
        assert_eq!(buffer.len(), 20 + 1 + 21);

        let mut input = buffer.as_slice();
        assert_eq!(input.read_hash_code().unwrap(), hash);
        assert_eq!(input.read_hash_code_nullable().unwrap(), None);
        assert_eq!(input.read_hash_code_nullable().unwrap(), Some(hash));
        assert!(input.read_hash_code().is_err());
    }

    #[test]
    fn of_file_matches_content_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.rs");
        std::fs::write(&path, "struct S;").unwrap();
        assert_eq!(
            HashCode::of_file(&path).unwrap(),
            HashCode::compute("struct S;")
        );
    }
}
