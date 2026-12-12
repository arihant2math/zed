//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/io.kt

use std::io::{self, Read, Write};

/// Binary readers in the format of Java's `DataInput` and IntelliJ's `DataInput` helpers.
pub trait IoDataInputExt: Read {
    /// Reads one byte, like `DataInput.readUnsignedByte`.
    fn read_u8(&mut self) -> io::Result<u8> {
        let mut byte = [0];
        self.read_exact(&mut byte)?;
        Ok(byte[0])
    }

    /// Reads a big-endian `i32`, like `DataInput.readInt`.
    fn read_i32(&mut self) -> io::Result<i32> {
        let mut bytes = [0; 4];
        self.read_exact(&mut bytes)?;
        Ok(i32::from_be_bytes(bytes))
    }

    /// Reads a string written by [`IoDataOutputExt::write_utf`], like `DataInput.readUTF`.
    fn read_utf(&mut self) -> io::Result<String> {
        let mut len = [0; 2];
        self.read_exact(&mut len)?;
        let mut bytes = vec![0; usize::from(u16::from_be_bytes(len))];
        self.read_exact(&mut bytes)?;
        if bytes.is_ascii() {
            return String::from_utf8(bytes).map_err(invalid_data);
        }

        let malformed = || invalid_data("malformed modified UTF-8 input");
        let continuation = |index: usize| match bytes.get(index) {
            Some(&byte) if byte & 0xC0 == 0x80 => Ok(u16::from(byte & 0x3F)),
            _ => Err(malformed()),
        };
        let mut units = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            let first = u16::from(bytes[index]);
            match first >> 4 {
                0..=7 => {
                    units.push(first);
                    index += 1;
                }
                12 | 13 => {
                    units.push(((first & 0x1F) << 6) | continuation(index + 1)?);
                    index += 2;
                }
                14 => {
                    units.push(
                        ((first & 0x0F) << 12)
                            | (continuation(index + 1)? << 6)
                            | continuation(index + 2)?,
                    );
                    index += 3;
                }
                _ => return Err(malformed()),
            }
        }
        String::from_utf16(&units).map_err(invalid_data)
    }

    /// Reads an `i32` in IntelliJ's variable-length `DataInputOutputUtil.readINT` format.
    fn read_var_int(&mut self) -> io::Result<i32> {
        let first = self.read_u8()?;
        if first < 192 {
            return Ok(i32::from(first));
        }
        let mut result = u32::from(first) - 192;
        let mut shift = 6;
        loop {
            let next = self.read_u8()?;
            if shift < 32 {
                result |= u32::from(next & 0x7F) << shift;
            }
            if next & 0x80 == 0 {
                return Ok(result as i32);
            }
            shift += 7;
        }
    }

    /// Reads an enum stored as its one-byte ordinal.
    fn read_enum<E: TryFrom<u8>>(&mut self) -> io::Result<E> {
        let ordinal = self.read_u8()?;
        E::try_from(ordinal).map_err(|_| invalid_data(format!("invalid enum ordinal {ordinal}")))
    }

    fn read_rs_result<T, E>(
        &mut self,
        ok_reader: impl FnOnce(&mut Self) -> io::Result<T>,
        err_reader: impl FnOnce(&mut Self) -> io::Result<E>,
    ) -> io::Result<Result<T, E>> {
        if self.read_u8()? != 0 {
            ok_reader(self).map(Ok)
        } else {
            err_reader(self).map(Err)
        }
    }
}

impl<R: Read + ?Sized> IoDataInputExt for R {}

/// Binary writers in the format of Java's `DataOutput` and IntelliJ's `DataOutput` helpers.
pub trait IoDataOutputExt: Write {
    /// Writes a big-endian `i32`, like `DataOutput.writeInt`.
    fn write_i32(&mut self, value: i32) -> io::Result<()> {
        self.write_all(&value.to_be_bytes())
    }

    /// Writes a string like `DataOutput.writeUTF`: a big-endian `u16` byte length followed by
    /// the modified UTF-8 encoding of its UTF-16 code units.
    fn write_utf(&mut self, value: &str) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(value.len());
        for unit in value.encode_utf16() {
            match unit {
                0x0001..=0x007F => bytes.push(unit as u8),
                0x0000 | 0x0080..=0x07FF => {
                    bytes.push(0xC0 | (unit >> 6) as u8);
                    bytes.push(0x80 | (unit & 0x3F) as u8);
                }
                _ => {
                    bytes.push(0xE0 | (unit >> 12) as u8);
                    bytes.push(0x80 | ((unit >> 6) & 0x3F) as u8);
                    bytes.push(0x80 | (unit & 0x3F) as u8);
                }
            }
        }
        let len = u16::try_from(bytes.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("encoded string too long: {} bytes", bytes.len()),
            )
        })?;
        self.write_all(&len.to_be_bytes())?;
        self.write_all(&bytes)
    }

    /// Writes an `i32` in IntelliJ's variable-length `DataInputOutputUtil.writeINT` format:
    /// values in `0..192` take one byte, everything else (including negative values) takes a
    /// 6-bit head followed by 7-bit groups.
    fn write_var_int(&mut self, value: i32) -> io::Result<()> {
        if (0..192).contains(&value) {
            return self.write_all(&[value as u8]);
        }
        let mut value = value as u32;
        let mut buffer = [0; 5];
        buffer[0] = 192 + (value & 0x3F) as u8;
        value >>= 6;
        let mut len = 1;
        while value >= 128 {
            buffer[len] = (value & 0x7F) as u8 | 0x80;
            value >>= 7;
            len += 1;
        }
        buffer[len] = value as u8;
        self.write_all(&buffer[..=len])
    }

    /// Writes an enum as its one-byte ordinal.
    fn write_enum<E: Into<u8>>(&mut self, value: E) -> io::Result<()> {
        self.write_all(&[value.into()])
    }

    fn write_rs_result<T, E>(
        &mut self,
        value: &Result<T, E>,
        ok_writer: impl FnOnce(&mut Self, &T) -> io::Result<()>,
        err_writer: impl FnOnce(&mut Self, &E) -> io::Result<()>,
    ) -> io::Result<()> {
        match value {
            Ok(ok) => {
                self.write_all(&[1])?;
                ok_writer(self, ok)
            }
            Err(err) => {
                self.write_all(&[0])?;
                err_writer(self, err)
            }
        }
    }
}

impl<W: Write + ?Sized> IoDataOutputExt for W {}

pub trait IoOutputStreamExt: Write {
    /// Copies all of `input` into this stream, returning the number of copied bytes.
    fn write_stream(&mut self, input: &mut (impl Read + ?Sized)) -> io::Result<u64> {
        io::copy(input, self)
    }
}

impl<W: Write + ?Sized> IoOutputStreamExt for W {}

/// An `InvalidData` error, for input that cannot be decoded.
pub fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn var_int_round_trip() {
        let values = [
            0,
            1,
            191,
            192,
            255,
            8191,
            8192,
            1 << 20,
            i32::MAX,
            -1,
            i32::MIN,
        ];
        let mut buffer = Vec::new();
        for value in values {
            buffer.write_var_int(value).unwrap();
        }
        let mut input = buffer.as_slice();
        for value in values {
            assert_eq!(input.read_var_int().unwrap(), value);
        }
        assert!(input.is_empty());
    }

    #[test]
    fn var_int_encoding() {
        let encode = |value| {
            let mut buffer = Vec::new();
            buffer.write_var_int(value).unwrap();
            buffer
        };
        assert_eq!(encode(191), [191]);
        assert_eq!(encode(192), [192, 3]);
        assert_eq!(encode(-1).len(), 5);
    }

    #[test]
    fn rs_result_round_trip() {
        let mut buffer = Vec::new();
        let ok: Result<i32, i32> = Ok(300);
        let err: Result<i32, i32> = Err(5);
        for value in [&ok, &err] {
            buffer
                .write_rs_result(
                    value,
                    |out, v| out.write_var_int(*v),
                    |out, e| out.write_var_int(*e),
                )
                .unwrap();
        }
        let mut input = buffer.as_slice();
        for expected in [ok, err] {
            let actual = input
                .read_rs_result(|input| input.read_var_int(), |input| input.read_var_int())
                .unwrap();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn fixed_width_round_trip() {
        let mut buffer = Vec::new();
        for value in [0, 1, -1, 0x1234_5678, i32::MIN, i32::MAX] {
            buffer.write_i32(value).unwrap();
        }
        assert_eq!(&buffer[12..16], [0x12, 0x34, 0x56, 0x78]);
        let mut input = buffer.as_slice();
        for value in [0, 1, -1, 0x1234_5678, i32::MIN, i32::MAX] {
            assert_eq!(input.read_i32().unwrap(), value);
        }
        assert!(input.is_empty());
        assert_eq!([0xFFu8].as_slice().read_u8().unwrap(), 0xFF);
        assert_eq!(
            [0u8; 3].as_slice().read_i32().unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn utf_encoding() {
        let encode = |value: &str| {
            let mut buffer = Vec::new();
            buffer.write_utf(value).unwrap();
            buffer
        };
        assert_eq!(encode(""), [0, 0]);
        assert_eq!(encode("ab"), [0, 2, b'a', b'b']);
        assert_eq!(encode("\0"), [0, 2, 0xC0, 0x80]);
        assert_eq!(encode("é"), [0, 2, 0xC3, 0xA9]);
        assert_eq!(encode("€"), [0, 3, 0xE2, 0x82, 0xAC]);
        assert_eq!(encode("😀"), [0, 6, 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80]);
    }

    #[test]
    fn utf_round_trip() {
        let values = [
            "",
            "serde",
            "\0",
            "naïve",
            "€ 5",
            "😀 emoji",
            "mixed\u{7FF}\u{800}",
        ];
        let mut buffer = Vec::new();
        for value in values {
            buffer.write_utf(value).unwrap();
        }
        let mut input = buffer.as_slice();
        for value in values {
            assert_eq!(input.read_utf().unwrap(), value);
        }
        assert!(input.is_empty());
    }

    #[test]
    fn utf_errors() {
        let too_long = "x".repeat(usize::from(u16::MAX) + 1);
        assert_eq!(
            Vec::new().write_utf(&too_long).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let mut buffer = Vec::new();
        buffer.write_utf(&too_long[1..]).unwrap();
        assert_eq!(buffer.as_slice().read_utf().unwrap(), too_long[1..]);

        let read = |bytes: &[u8]| bytes.to_vec().as_slice().read_utf().map_err(|e| e.kind());
        assert_eq!(read(&[0, 1, 0xC3]), Err(io::ErrorKind::InvalidData));
        assert_eq!(read(&[0, 2, 0xC3, 0x29]), Err(io::ErrorKind::InvalidData));
        assert_eq!(read(&[0, 1, 0x80]), Err(io::ErrorKind::InvalidData));
        assert_eq!(read(&[0, 3, b'a']), Err(io::ErrorKind::UnexpectedEof));
    }
}
