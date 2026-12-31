//! What an image of the firmware looks like, as `espflash save-image` makes
//! it, and the hash at its end.

use heapless::String;
use sha2::{Digest, Sha256};

/// Bytes at the start that `check` needs.
pub const HEAD: usize = 0x70;
/// The last bytes are the SHA-256 of all before them.
pub const HASH: usize = 32;

const MAGIC: u8 = 0xe9;
/// Where the number of the chip is, and that of the ESP32-S3.
const CHIP: usize = 12;
const ESP32_S3: u16 = 9;
/// Is 1 if the hash is there.
const HASHED: usize = 23;
/// The descriptor of the application is the first thing after the headers.
const DESCRIPTOR: usize = 0x20;
const DESCRIPTOR_MAGIC: u32 = 0xabcd_5432;
const VERSION: usize = DESCRIPTOR + 16;
const PROJECT: usize = DESCRIPTOR + 48;
const TEXT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// Not an image of an application.
    NotAnImage,
    /// For another chip.
    Chip,
    /// Another firmware.
    Project,
    /// Without the hash nobody can tell whether it is whole.
    NoHash,
}

impl Wrong {
    pub fn text(self) -> &'static str {
        match self {
            Wrong::NotAnImage => "This is not a firmware image.",
            Wrong::Chip => "This image is not for an ESP32-S3.",
            Wrong::Project => "This is the image of another firmware.",
            Wrong::NoHash => "This image has no hash at its end.",
        }
    }
}

fn text(field: &[u8]) -> &[u8] {
    field.split(|&b| b == 0).next().unwrap_or(field)
}

/// Checks the start of an image of the firmware `project`, and gives its
/// version.
pub fn check(head: &[u8], project: &str) -> Result<String<TEXT>, Wrong> {
    if head.len() < HEAD || head[0] != MAGIC {
        return Err(Wrong::NotAnImage);
    }
    if u16::from_le_bytes([head[CHIP], head[CHIP + 1]]) != ESP32_S3 {
        return Err(Wrong::Chip);
    }
    if head[DESCRIPTOR..DESCRIPTOR + 4] != DESCRIPTOR_MAGIC.to_le_bytes() {
        return Err(Wrong::NotAnImage);
    }
    if text(&head[PROJECT..PROJECT + TEXT]) != project.as_bytes() {
        return Err(Wrong::Project);
    }
    if head[HASHED] != 1 {
        return Err(Wrong::NoHash);
    }
    let version = text(&head[VERSION..VERSION + TEXT]).iter();
    Ok(version
        .map(|&b| if b.is_ascii_graphic() { b.into() } else { '?' })
        .collect())
}

/// Compares the hash at the end of an image that comes in pieces.
pub struct Check {
    hasher: Sha256,
    /// Bytes before the hash that are still to come.
    left: usize,
    end: heapless::Vec<u8, HASH>,
}

impl Check {
    /// For an image of `length` bytes; None if it is too short for one.
    pub fn new(length: usize) -> Option<Self> {
        Some(Check {
            hasher: Sha256::new(),
            left: length.checked_sub(HASH).filter(|&n| n >= HEAD)?,
            end: heapless::Vec::new(),
        })
    }

    pub fn update(&mut self, piece: &[u8]) {
        let (hashed, end) = piece.split_at(self.left.min(piece.len()));
        self.hasher.update(hashed);
        self.left -= hashed.len();
        // More than the hash is not in an image of that length.
        let _ = self.end.extend_from_slice(end);
    }

    /// Whether all came, and unchanged.
    pub fn whole(self) -> bool {
        self.left == 0 && self.hasher.finalize()[..] == self.end[..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(length: usize) -> Vec<u8> {
        let mut image: Vec<u8> = (0..length - HASH).map(|i| (i * 7) as u8).collect();
        image[0] = MAGIC;
        image[CHIP..CHIP + 2].copy_from_slice(&[9, 0]);
        image[HASHED] = 1;
        image[DESCRIPTOR..DESCRIPTOR + 4].copy_from_slice(&[0x32, 0x54, 0xcd, 0xab]);
        image[VERSION..VERSION + 64].fill(0);
        image[VERSION..VERSION + 5].copy_from_slice(b"1.2+a");
        image[PROJECT..PROJECT + 4].copy_from_slice(b"mine");
        let hash = Sha256::digest(&image);
        image.extend_from_slice(&hash);
        image
    }

    fn whole(image: &[u8], length: usize, piece: usize) -> bool {
        let mut check = Check::new(length).unwrap();
        image.chunks(piece).for_each(|p| check.update(p));
        check.whole()
    }

    #[test]
    fn reads_the_head() {
        let good = image(1000);
        assert_eq!(check(&good, "mine").unwrap(), "1.2+a");
        assert_eq!(check(&good, "min"), Err(Wrong::Project));
        assert_eq!(check(&good[..HEAD - 1], "mine"), Err(Wrong::NotAnImage));
        for (place, wrong) in [
            (0, Wrong::NotAnImage),
            (CHIP, Wrong::Chip),
            (HASHED, Wrong::NoHash),
            (DESCRIPTOR, Wrong::NotAnImage),
            (PROJECT, Wrong::Project),
        ] {
            let mut bad = good.clone();
            bad[place] ^= 0x10;
            assert_eq!(check(&bad, "mine"), Err(wrong));
        }
    }

    #[test]
    fn finds_the_hash_wherever_the_pieces_end() {
        for length in [4096, 4097, 4100, 4096 + 31, 4096 + 32, 4096 + 33] {
            let image = image(length);
            for piece in [1, 1000, 4096] {
                assert!(whole(&image, length, piece), "{length}, {piece}");
            }
        }
    }

    #[test]
    fn notices_what_is_not_whole() {
        let mut image = image(5000);
        assert!(!whole(&image[..4999], 5000, 4096));
        assert!(!whole(&image[..4000], 4000, 4096));
        assert!(!whole(&image, 4999, 4096));
        image[3000] ^= 1;
        assert!(!whole(&image, 5000, 4096));
        assert!(Check::new(HASH + HEAD - 1).is_none());
    }
}
