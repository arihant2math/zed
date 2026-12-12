//! Strings in the length-prefixed format of IntelliJ's `IOUtil.writeUTF`.

use std::io::{self, Read, Write};

use rover_base::stdext::io::{IoDataInputExt, IoDataOutputExt, invalid_data};

/// Strings shorter than this many bytes are written as a length byte followed by their bytes;
/// longer ones as this marker, a variable-length length and their bytes.
const LONG_STRING_MARKER: u8 = 0xFF;

pub(crate) fn write_utf<W: Write + ?Sized>(out: &mut W, value: &str) -> io::Result<()> {
    if value.len() < usize::from(LONG_STRING_MARKER) {
        out.write_all(&[value.len() as u8])?;
    } else {
        let len = i32::try_from(value.len())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        out.write_all(&[LONG_STRING_MARKER])?;
        out.write_var_int(len)?;
    }
    out.write_all(value.as_bytes())
}

pub(crate) fn read_utf<R: Read + ?Sized>(input: &mut R) -> io::Result<String> {
    let first = input.read_u8()?;
    let len = if first == LONG_STRING_MARKER {
        usize::try_from(input.read_var_int()?).map_err(invalid_data)?
    } else {
        usize::from(first)
    };
    let mut bytes = Vec::new();
    input.take(len as u64).read_to_end(&mut bytes)?;
    if bytes.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    String::from_utf8(bytes).map_err(invalid_data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(value: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        write_utf(&mut bytes, value).unwrap();
        assert_eq!(read_utf(&mut bytes.as_slice()).unwrap(), value);
        bytes
    }

    #[test]
    fn short_strings_have_a_length_byte() {
        assert_eq!(round_trip(""), [0]);
        assert_eq!(round_trip("ab"), [2, b'a', b'b']);
        assert_eq!(round_trip(&"x".repeat(254))[0], 254);
    }

    #[test]
    fn long_strings_have_a_marker_and_a_var_int_length() {
        let bytes = round_trip(&"x".repeat(300));
        assert_eq!(bytes[0], LONG_STRING_MARKER);
        let mut rest = &bytes[1..];
        assert_eq!(rest.read_var_int().unwrap(), 300);
        assert_eq!(rest.len(), 300);
    }

    #[test]
    fn truncated_input_is_an_error() {
        let error = read_utf(&mut [3, b'a'].as_slice()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }
}
