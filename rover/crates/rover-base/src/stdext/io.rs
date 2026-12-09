//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/io.kt

use std::io::{self, Read, Write};

/// Binary readers in the format of IntelliJ's `DataInput` helpers.
pub trait IoDataInputExt: Read {
    /// Reads an `i32` in IntelliJ's variable-length `DataInputOutputUtil.readINT` format.
    fn read_var_int(&mut self) -> io::Result<i32> {
        let first = read_u8(self)?;
        if first < 192 {
            return Ok(i32::from(first));
        }
        let mut result = u32::from(first) - 192;
        let mut shift = 6;
        loop {
            let next = read_u8(self)?;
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
        let ordinal = read_u8(self)?;
        E::try_from(ordinal).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid enum ordinal {ordinal}"),
            )
        })
    }

    fn read_rs_result<T, E>(
        &mut self,
        ok_reader: impl FnOnce(&mut Self) -> io::Result<T>,
        err_reader: impl FnOnce(&mut Self) -> io::Result<E>,
    ) -> io::Result<Result<T, E>> {
        if read_u8(self)? != 0 {
            ok_reader(self).map(Ok)
        } else {
            err_reader(self).map(Err)
        }
    }
}

impl<R: Read + ?Sized> IoDataInputExt for R {}

/// Binary writers in the format of IntelliJ's `DataOutput` helpers.
pub trait IoDataOutputExt: Write {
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

fn read_u8<R: Read + ?Sized>(input: &mut R) -> io::Result<u8> {
    let mut byte = [0];
    input.read_exact(&mut byte)?;
    Ok(byte[0])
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
}
