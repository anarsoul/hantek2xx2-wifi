//! The WiFi network that the bridge connects to, and those it finds.

use heapless::{String, Vec};

/// Bytes of the longest name of a network.
pub const SSID: usize = 32;
/// Bytes of the longest password: 64 is the key itself, in hexadecimal.
pub const PASSWORD: usize = 64;

/// Bytes of a saved network at the most.
pub const SAVED: usize = 3 + SSID + PASSWORD;
/// The first byte of a saved network: the version of the format.
const VERSION: u8 = 1;

#[derive(Clone, PartialEq, Eq)]
pub struct Network {
    pub ssid: String<SSID>,
    /// Empty for an open network.
    pub password: String<PASSWORD>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Ssid,
    Password,
}

impl Network {
    pub fn new(ssid: &str, password: &str) -> Result<Self, Invalid> {
        let key = password.len() == PASSWORD && password.bytes().all(|b| b.is_ascii_hexdigit());
        if !(password.is_empty() || (8..PASSWORD).contains(&password.len()) || key) {
            return Err(Invalid::Password);
        }
        if ssid.is_empty() {
            return Err(Invalid::Ssid);
        }
        Ok(Network {
            ssid: ssid.try_into().map_err(|_| Invalid::Ssid)?,
            password: password.try_into().map_err(|_| Invalid::Password)?,
        })
    }

    /// The bytes to save: the version, and each text after its length.
    pub fn to_bytes(&self) -> Vec<u8, SAVED> {
        let mut bytes = Vec::new();
        // It has room for the longest ones.
        let _ = bytes.push(VERSION);
        for text in [self.ssid.as_bytes(), self.password.as_bytes()] {
            let _ = bytes.push(text.len() as u8);
            let _ = bytes.extend_from_slice(text);
        }
        bytes
    }

    /// None if it is not what `to_bytes` made.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        fn text(bytes: &[u8]) -> Option<(&str, &[u8])> {
            let (&len, rest) = bytes.split_first()?;
            let (text, rest) = rest.split_at_checked(len.into())?;
            Some((core::str::from_utf8(text).ok()?, rest))
        }
        let (&VERSION, rest) = bytes.split_first()? else {
            return None;
        };
        let (ssid, rest) = text(rest)?;
        let (password, rest) = text(rest)?;
        if !rest.is_empty() {
            return None;
        }
        Network::new(ssid, password).ok()
    }
}

/// A network that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub ssid: String<SSID>,
    /// In dBm.
    pub signal: i8,
    pub open: bool,
}

/// The networks found, the strongest first, each name once.
#[derive(Clone, Default)]
pub struct List(Vec<Found, 24>);

impl List {
    pub const fn new() -> Self {
        List(Vec::new())
    }

    pub fn add(&mut self, found: Found) {
        // A hidden one has no name.
        if found.ssid.is_empty() {
            return;
        }
        if let Some(i) = self.0.iter().position(|f| f.ssid == found.ssid) {
            if self.0[i].signal >= found.signal {
                return;
            }
            self.0.remove(i);
        }
        let place = self.0.iter().position(|f| f.signal < found.signal);
        let place = place.unwrap_or(self.0.len());
        if self.0.is_full() {
            if place == self.0.len() {
                return;
            }
            self.0.pop();
        }
        let _ = self.0.insert(place, found);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Found> {
        self.0.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads() {
        let long = ("s".repeat(SSID), "f".repeat(PASSWORD));
        for (ssid, password) in [("home", "12345678"), ("Кафе", ""), (&long.0, &long.1)] {
            let network = Network::new(ssid, password).unwrap();
            let bytes = network.to_bytes();
            assert!(Network::from_bytes(&bytes) == Some(network));
            assert!(Network::from_bytes(&bytes[..bytes.len() - 1]).is_none());
        }
    }

    #[test]
    fn refuses_what_is_not_saved_by_it() {
        assert!(Network::from_bytes(&[]).is_none());
        assert!(Network::from_bytes(&[0xff; SAVED]).is_none());
        let mut bytes = Network::new("home", "12345678").unwrap().to_bytes();
        bytes[0] = VERSION + 1;
        assert!(Network::from_bytes(&bytes).is_none());
    }

    #[test]
    fn checks_the_lengths() {
        let new = |ssid: &str, password: &str| Network::new(ssid, password).err();
        assert_eq!(new("", ""), Some(Invalid::Ssid));
        assert_eq!(new(&"s".repeat(33), ""), Some(Invalid::Ssid));
        assert_eq!(new("a", "1234567"), Some(Invalid::Password));
        assert_eq!(new("a", &"x".repeat(63)), None);
        assert_eq!(new("a", &"x".repeat(64)), Some(Invalid::Password));
        assert_eq!(new("a", &"a".repeat(64)), None);
        assert_eq!(new("a", &"a".repeat(65)), Some(Invalid::Password));
    }

    fn found(ssid: &str, signal: i8) -> Found {
        Found {
            ssid: ssid.try_into().unwrap(),
            signal,
            open: false,
        }
    }

    #[test]
    fn lists_the_strongest_first_and_once() {
        let mut list = List::new();
        for (ssid, signal) in [("a", -70), ("b", -50), ("a", -40), ("b", -60), ("", -10)] {
            list.add(found(ssid, signal));
        }
        let names: std::vec::Vec<_> = list.iter().map(|f| (f.ssid.as_str(), f.signal)).collect();
        assert_eq!(names, [("a", -40), ("b", -50)]);
    }

    #[test]
    fn a_full_list_keeps_the_strongest() {
        let mut list = List::new();
        for i in 0..40i8 {
            list.add(found(&format!("n{i}"), -90 + i));
        }
        list.add(found("weak", -100));
        assert_eq!(list.iter().count(), 24);
        assert_eq!(list.iter().next().unwrap().signal, -51);
        assert!(list.iter().all(|f| f.signal >= -74));
    }
}
