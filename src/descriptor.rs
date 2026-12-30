//! USB string descriptors, by which the bridge knows the scope.

use heapless::String;

/// The manufacturer string of hantek2xx2-fw. Its USB IDs are test numbers
/// that other devices may have too and that will change; this string stays
/// (`docs/scpi.md` there).
pub const MANUFACTURER: &str = "hantek2xx2-fw";

/// Bytes of the longest string descriptor that is read.
pub const LONGEST: usize = 64;

/// `bDescriptorType` of a string descriptor.
const STRING: u8 = 3;

/// The text of a string descriptor, which is in UTF-16LE. None if it is not
/// a whole one. A character that is not valid becomes U+FFFD.
pub fn string(bytes: &[u8]) -> Option<String<LONGEST>> {
    let (&len, &kind) = (bytes.first()?, bytes.get(1)?);
    if kind != STRING {
        return None;
    }
    let units = bytes.get(2..usize::from(len))?;
    let units = units.as_chunks().0.iter().map(|&u| u16::from_le_bytes(u));
    let mut text = String::new();
    for c in char::decode_utf16(units) {
        text.push(c.unwrap_or(char::REPLACEMENT_CHARACTER)).ok()?;
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(text: &str) -> Vec<u8> {
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        [&[units.len() as u8 + 2, STRING], units.as_slice()].concat()
    }

    #[test]
    fn reads_the_manufacturer() {
        let bytes = descriptor(MANUFACTURER);
        assert_eq!(string(&bytes).unwrap(), MANUFACTURER);
    }

    #[test]
    fn ignores_what_follows() {
        let mut bytes = descriptor("Hantek 2C72");
        bytes.resize(LONGEST, 0xff);
        assert_eq!(string(&bytes).unwrap(), "Hantek 2C72");
    }

    #[test]
    fn refuses_a_broken_one() {
        let bytes = descriptor("Hantek 2C72");
        assert_eq!(string(&bytes[..bytes.len() - 1]), None);
        assert_eq!(string(&[]), None);
        assert_eq!(string(&[1, STRING]), None);
        assert_eq!(string(&[4, 2, 0x41, 0]), None);
    }

    #[test]
    fn replaces_half_a_pair() {
        assert_eq!(string(&[4, STRING, 0x00, 0xd8]).unwrap(), "\u{fffd}");
    }
}
