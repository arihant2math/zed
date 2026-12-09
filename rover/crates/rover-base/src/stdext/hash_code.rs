//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/HashCode.kt

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

/// A deterministic 128-bit content hash (SipHash-2-4 with 128-bit output and fixed keys), stable
/// across processes and platforms.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HashCode([u8; HashCode::ARRAY_LEN]);

impl HashCode {
    pub const ARRAY_LEN: usize = 16;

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
    hasher: SipHasher128,
}

impl HashCodeWriter {
    fn new() -> HashCodeWriter {
        HashCodeWriter {
            hasher: SipHasher128::new(0x0706_0504_0302_0100, 0x0f0e_0d0c_0b0a_0908),
        }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.hasher.write(bytes);
    }

    fn finish(self) -> HashCode {
        HashCode(self.hasher.finish())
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

/// SipHash-2-4 with the 128-bit output variant of the reference implementation.
#[derive(Debug, Clone)]
struct SipHasher128 {
    v0: u64,
    v1: u64,
    v2: u64,
    v3: u64,
    tail: u64,
    tail_len: usize,
    length: usize,
}

impl SipHasher128 {
    fn new(k0: u64, k1: u64) -> SipHasher128 {
        SipHasher128 {
            v0: k0 ^ 0x736f_6d65_7073_6575,
            v1: k1 ^ 0x646f_7261_6e64_6f6d ^ 0xee,
            v2: k0 ^ 0x6c79_6765_6e65_7261,
            v3: k1 ^ 0x7465_6462_7974_6573,
            tail: 0,
            tail_len: 0,
            length: 0,
        }
    }

    fn round(&mut self) {
        self.v0 = self.v0.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(13) ^ self.v0;
        self.v0 = self.v0.rotate_left(32);
        self.v2 = self.v2.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(16) ^ self.v2;
        self.v0 = self.v0.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(21) ^ self.v0;
        self.v2 = self.v2.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(17) ^ self.v2;
        self.v2 = self.v2.rotate_left(32);
    }

    fn compress(&mut self, block: u64) {
        self.v3 ^= block;
        self.round();
        self.round();
        self.v0 ^= block;
    }

    fn write(&mut self, mut bytes: &[u8]) {
        self.length += bytes.len();

        if self.tail_len > 0 {
            let fill = (8 - self.tail_len).min(bytes.len());
            for (i, &byte) in bytes[..fill].iter().enumerate() {
                self.tail |= u64::from(byte) << (8 * (self.tail_len + i));
            }
            self.tail_len += fill;
            bytes = &bytes[fill..];
            if self.tail_len < 8 {
                return;
            }
            self.compress(self.tail);
            self.tail = 0;
            self.tail_len = 0;
        }

        let (blocks, remainder) = bytes.as_chunks::<8>();
        for block in blocks {
            self.compress(u64::from_le_bytes(*block));
        }
        for (i, &byte) in remainder.iter().enumerate() {
            self.tail |= u64::from(byte) << (8 * i);
        }
        self.tail_len = remainder.len();
    }

    fn finish(mut self) -> [u8; HashCode::ARRAY_LEN] {
        let last = ((self.length as u64) << 56) | self.tail;
        self.compress(last);

        self.v2 ^= 0xee;
        for _ in 0..4 {
            self.round();
        }
        let low = self.v0 ^ self.v1 ^ self.v2 ^ self.v3;

        self.v1 ^= 0xdd;
        for _ in 0..4 {
            self.round();
        }
        let high = self.v0 ^ self.v1 ^ self.v2 ^ self.v3;

        let mut result = [0; HashCode::ARRAY_LEN];
        result[..8].copy_from_slice(&low.to_le_bytes());
        result[8..].copy_from_slice(&high.to_le_bytes());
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
    fn siphash128_reference_vectors() {
        // Key 00..0f, message 00..(n-1), from the SipHash reference `vectors.h`.
        let hash = |len: u8| {
            let mut writer = HashCodeWriter::new();
            writer.update(&(0..len).collect::<Vec<u8>>());
            writer.finish().to_string()
        };
        assert_eq!(hash(0), "a3817f04ba25a8e66df67214c7550293");
        assert_eq!(hash(1), "da87c1d86b99af44347659119b22fc45");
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
        assert_eq!(HashCode::from_byte_array(&[0; 20]), None);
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
        assert_eq!(buffer.len(), 16 + 1 + 17);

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
