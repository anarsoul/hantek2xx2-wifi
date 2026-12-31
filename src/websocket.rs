//! WebSocket (RFC 6455) on the port of the scope, for a program that runs in
//! a web browser: it cannot open a TCP port. Only what that takes: the bytes
//! of the messages are those of the serial port, however they are divided
//! into messages. As `src/sim/websocket.rs` of hantek2xx2-fw.
//!
//! A browser may let any page of the web connect to the bridge, and tells in
//! `Origin` where the page is from. Only those of the computer itself, of the
//! bridge and of OpenOSC Panel are taken. A page can also send other requests
//! than that of a WebSocket, with commands in them: all of those are refused.

use heapless::{String, Vec};
use sha1::{Digest, Sha1};

use crate::http::Request;

/// What a request of a browser can begin with.
const METHODS: [&[u8]; 7] = [
    b"GET ",
    b"POST ",
    b"HEAD ",
    b"OPTIONS ",
    b"PUT ",
    b"PATCH ",
    b"DELETE ",
];
/// Where OpenOSC Panel is (https://fyfar.github.io/openosc-panel/). An
/// origin has no path: the other pages of its author are taken too.
const PANEL: &str = "https://fyfar.github.io";

const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;
/// The only or the last part of a message.
const LAST: u8 = 0x80;
const MASKED: u8 = 0x80;

/// Bytes that a ping or a close can carry.
const CONTROL: usize = 125;
/// Bytes of the longest head that comes: with 8 for the length and the mask.
const HEAD: usize = 14;

/// What a connection begins with.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// A request of HTTP. No SCPI command begins so.
    Request,
    Plain,
    /// It can still be either.
    More,
}

pub fn start(bytes: &[u8]) -> Start {
    if METHODS.iter().any(|m| bytes.starts_with(m)) {
        Start::Request
    } else if METHODS.iter().any(|m| m.starts_with(bytes)) {
        Start::More
    } else {
        Start::Plain
    }
}

/// The status, with more lines of the head after it, and the reason.
pub type Refusal = (&'static str, &'static str);
/// The value of `Sec-WebSocket-Accept`.
pub type Accept = String<28>;

/// The answer to a request. `name` and `address` are those of the bridge.
pub fn answer(request: &Request, name: &str, address: [u8; 4]) -> Result<Accept, Refusal> {
    let upgrade = request
        .upgrade
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    if request.method != "GET" || !upgrade {
        return Err((
            "426 Upgrade Required\r\nUpgrade: websocket",
            "This port takes SCPI commands, also as a WebSocket. The page is on port 80.",
        ));
    }
    // A program that is not a browser sends no origin. It could use the
    // plain port as well.
    let allowed = request
        .origin
        .is_none_or(|o| is_local(o) || o == PANEL || request.is_from_here(name, address));
    if !allowed {
        return Err(("403 Forbidden", "Web pages from there may not connect."));
    }
    if request.version != Some("13") {
        return Err((
            "426 Upgrade Required\r\nSec-WebSocket-Version: 13",
            "Only version 13 of WebSocket is supported.",
        ));
    }
    let Some(key) = request.key else {
        return Err(("400 Bad Request", "The request has no key."));
    };
    // Nothing may be sent before the answer.
    if request.length != 0 || !request.body.is_empty() {
        return Err(("400 Bad Request", "The request has a body."));
    }
    Ok(accept(key))
}

/// A page that a server on the computer of the browser sent. Not `null`: any
/// page of the web can have that, in a frame.
fn is_local(origin: &str) -> bool {
    let Some((_, host)) = origin.split_once("://") else {
        return false;
    };
    // The port, after the `]` of an IPv6 address.
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    ["localhost", "127.0.0.1", "[::1]"].contains(&host)
}

/// What shows that the request was understood (RFC 6455, 4.2.2). SHA-1
/// protects nothing here.
fn accept(key: &str) -> Accept {
    let digest = Sha1::new()
        .chain_update(key)
        .chain_update("258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
        .finalize();
    base64(&digest)
}

/// `N` has to be enough: what does not fit is left out.
fn base64<const N: usize>(bytes: &[u8]) -> String<N> {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in bytes.chunks(3) {
        let bits = (0..3).fold(0, |bits, i| {
            bits << 8 | usize::from(group.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            let _ = text.push(if i <= group.len() {
                DIGITS[bits >> (18 - 6 * i) & 63].into()
            } else {
                '='
            });
        }
    }
    text
}

/// Room for the head of a message, see `message`.
pub const ROOM: usize = 4;

/// Makes a message of the `n` bytes after the first `ROOM` of `bytes`, and
/// gives where it begins. It ends with the bytes.
pub fn message(bytes: &mut [u8], n: u16) -> usize {
    if usize::from(n) <= CONTROL {
        bytes[2..ROOM].copy_from_slice(&[LAST | BINARY, n as u8]);
        2
    } else {
        let [high, low] = n.to_be_bytes();
        bytes[..ROOM].copy_from_slice(&[LAST | BINARY, 126, high, low]);
        0
    }
}

/// A whole frame to send back.
pub type Frame = Vec<u8, { 2 + CONTROL }>;

fn control(opcode: u8, payload: &[u8]) -> Frame {
    let mut frame = Frame::new();
    let _ = frame.extend_from_slice(&[LAST | opcode, payload.len() as u8]);
    let _ = frame.extend_from_slice(payload);
    frame
}

/// Closes the connection after `Invalid`: 1002, a protocol error.
pub fn protocol_error() -> Frame {
    control(CLOSE, &1002u16.to_be_bytes())
}

/// Whether it closes the connection, so that nothing may follow.
pub fn is_close(frame: &Frame) -> bool {
    frame.first() == Some(&(LAST | CLOSE))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Received<'a> {
    /// Bytes for the scope.
    Bytes(&'a [u8]),
    /// The answer to a ping.
    Pong(Frame),
    /// The browser closes the connection. The frame is the answer to it.
    Close(Frame),
    /// Nothing yet.
    Nothing,
}

/// It is not what a browser sends.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;

/// Takes the frames of a browser apart, as the bytes come: a frame can be
/// longer than the memory.
#[derive(Default)]
pub struct Decoder {
    head: Vec<u8, HEAD>,
    /// Bytes of the payload that are still to come.
    left: u64,
    mask: [u8; 4],
    /// The payload of a ping or a close.
    control: Vec<u8, CONTROL>,
}

impl Decoder {
    /// Takes some of `bytes`, at least one if there is one, and gives how
    /// many. To be called again with the rest.
    pub fn next<'a>(&mut self, bytes: &'a mut [u8]) -> Result<(usize, Received<'a>), Invalid> {
        let mut used = 0;
        while !self.in_payload() {
            let Some(&byte) = bytes.get(used) else {
                return Ok((used, Received::Nothing));
            };
            used += 1;
            let _ = self.head.push(byte);
            self.read_head()?;
        }
        let rest = &mut bytes[used..];
        let n = usize::try_from(self.left).map_or(rest.len(), |left| left.min(rest.len()));
        let payload = &mut rest[..n];
        for byte in payload.iter_mut() {
            *byte ^= self.mask[0];
            self.mask.rotate_left(1);
        }
        used += n;
        self.left -= n as u64;
        let opcode = self.head[0] & 0x0f;
        if self.left == 0 {
            self.head.clear();
        }
        if opcode <= BINARY {
            return Ok((used, Received::Bytes(payload)));
        }
        let _ = self.control.extend_from_slice(payload);
        if self.left > 0 {
            return Ok((used, Received::Nothing));
        }
        let received = match opcode {
            // With the reason that came.
            CLOSE => Received::Close(control(CLOSE, &self.control)),
            PING => Received::Pong(control(PONG, &self.control)),
            _ => Received::Nothing,
        };
        self.control.clear();
        Ok((used, received))
    }

    /// Bytes of the head, as far as it tells; 2 at the least.
    fn head_length(&self) -> usize {
        match self.head.get(1).map(|b| b & !MASKED) {
            None => 2,
            Some(126) => 8,
            Some(127) => HEAD,
            Some(_) => 6,
        }
    }

    fn in_payload(&self) -> bool {
        self.head.len() == self.head_length()
    }

    /// Looks at the head after each byte of it.
    fn read_head(&mut self) -> Result<(), Invalid> {
        if let [first, second] = self.head[..] {
            let (opcode, length) = (first & 0x0f, second & !MASKED);
            let known = match opcode {
                // 0 is the next part of a message.
                0..=BINARY => true,
                CLOSE..=PONG => first & LAST != 0 && usize::from(length) <= CONTROL,
                _ => false,
            };
            // A browser masks everything it sends, and no extension was
            // agreed on that would use the three bits.
            if !known || second & MASKED == 0 || first & 0x70 != 0 {
                return Err(Invalid);
            }
        }
        if self.in_payload() {
            let (length, mask) = self.head[1..].split_at(self.head.len() - 5);
            self.left = match length {
                [short] => (short & !MASKED).into(),
                [_, long @ ..] => long.iter().fold(0, |n, &b| n << 8 | u64::from(b)),
                [] => 0,
            };
            self.mask.copy_from_slice(mask);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{Parsed, parse};

    const REQUEST: &str = "GET /scpi HTTP/1.1\r\nHost: 10.0.0.7:5025\r\n\
        Connection: keep-alive, Upgrade\r\nupgrade: WebSocket\r\nOrigin: ORIGIN\r\n\
        Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";

    fn ask(request: &str) -> Result<Accept, Refusal> {
        let Parsed::Head(request) = parse(request.as_bytes()) else {
            panic!("{request}");
        };
        answer(&request, "hantek-12ab", [10, 0, 0, 7])
    }

    #[test]
    fn knows_a_request() {
        assert_eq!(start(b""), Start::More);
        assert_eq!(start(b"GE"), Start::More);
        assert_eq!(start(b"OPTIONS"), Start::More);
        assert_eq!(start(b"GET / HTTP/1.1\r\n"), Start::Request);
        assert_eq!(start(b"POST /"), Start::Request);
        for plain in [&b"*IDN?\n"[..], b"GENF:STAT?\n", b"GET\n", b"get ", b"\n"] {
            assert_eq!(start(plain), Start::Plain, "{plain:?}");
        }
    }

    #[test]
    fn encodes() {
        assert_eq!(
            ["", "f", "fo", "foo", "foob"].map(|s| base64::<8>(s.as_bytes())),
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }

    #[test]
    fn shakes_hands() {
        // The example of RFC 6455, 1.3.
        let local = REQUEST.replace("ORIGIN", "http://localhost:5173");
        assert_eq!(ask(&local).unwrap(), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert!(ask(&REQUEST.replace("Origin: ORIGIN\r\n", "")).is_ok());

        let status = |request: std::string::String| ask(&request).unwrap_err().0;
        assert!(status("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n".into()).starts_with("426"));
        assert!(status(local.replace("GET ", "POST ")).starts_with("426"));
        assert!(status(local.replace(": 13", ": 8")).starts_with("426"));
        assert!(status(local.replace("Sec-WebSocket-Key", "X")).starts_with("400"));
        assert!(status(local + "*IDN?\n").starts_with("400"));
    }

    #[test]
    fn takes_only_known_origins() {
        for origin in [
            "http://localhost",
            "http://localhost:5173",
            "https://127.0.0.1:8443",
            "http://[::1]",
            "http://[::1]:80",
            "https://fyfar.github.io",
            "http://10.0.0.7",
        ] {
            assert!(ask(&REQUEST.replace("ORIGIN", origin)).is_ok(), "{origin}");
        }
        for origin in [
            "null",
            "",
            "https://example.com",
            "http://localhost.example.com",
            "http://example.com:5173",
            "http://localhost:80.example.com",
            "http://127.0.0.1.example.com",
            "http://user@localhost",
            "http://10.0.0.8",
            "http://fyfar.github.io",
        ] {
            let refusal = ask(&REQUEST.replace("ORIGIN", origin)).unwrap_err();
            assert!(refusal.0.starts_with("403"), "{origin}");
        }
        // The page of the bridge, by its name.
        let own = REQUEST
            .replace("ORIGIN", "http://hantek-12ab.local")
            .replace("10.0.0.7", "hantek-12ab.local");
        assert!(ask(&own).is_ok());
        // A name of another site that leads to the address of the bridge.
        let other = REQUEST
            .replace("ORIGIN", "http://example.com")
            .replace("10.0.0.7", "example.com");
        assert!(ask(&other).is_err());
    }

    /// As a browser sends it.
    fn masked(opcode: u8, payload: &[u8]) -> std::vec::Vec<u8> {
        let mask = [1, 2, 3, 250];
        let mut frame = vec![LAST | opcode];
        match payload.len() {
            n @ 0..126 => frame.push(MASKED | n as u8),
            n @ 126..0x10000 => {
                frame.push(MASKED | 126);
                frame.extend((n as u16).to_be_bytes());
            }
            n => {
                frame.push(MASKED | 127);
                frame.extend((n as u64).to_be_bytes());
            }
        }
        frame.extend(mask);
        frame.extend(payload.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        frame
    }

    /// All bytes for the scope and all answers, from parts of `size` bytes.
    fn decode(frames: &[u8], size: usize) -> Result<(std::vec::Vec<u8>, Vec<Frame, 8>), Invalid> {
        let mut decoder = Decoder::default();
        let (mut bytes, mut answers) = (std::vec::Vec::new(), Vec::new());
        for part in frames.to_vec().chunks_mut(size) {
            let mut at = 0;
            while at < part.len() {
                let (used, received) = decoder.next(&mut part[at..])?;
                assert!(used > 0);
                at += used;
                match received {
                    Received::Bytes(b) => bytes.extend(b),
                    Received::Pong(f) | Received::Close(f) => answers.push(f).unwrap(),
                    Received::Nothing => {}
                }
            }
        }
        Ok((bytes, answers))
    }

    #[test]
    fn reads_frames_of_any_length() {
        for length in [0, 1, 5, 125, 126, 0xffff, 0x10000] {
            let payload: std::vec::Vec<u8> = (0..length).map(|i| i as u8).collect();
            for size in [1, 7, 256, 0x20000] {
                let (bytes, answers) = decode(&masked(BINARY, &payload), size).unwrap();
                assert!(bytes == payload && answers.is_empty(), "{length} {size}");
            }
        }
    }

    #[test]
    fn reads_frames_divided_anywhere() {
        let mut frames = masked(1, b"*ID");
        // The first part of a message.
        frames[0] &= !LAST;
        frames.extend(masked(PING, b"ping"));
        frames.extend(masked(0, b"N?\n"));
        frames.extend(masked(PING, b""));
        frames.extend(masked(PONG, b"x"));
        frames.extend(masked(BINARY, &[b'x'; 200]));
        frames.extend(masked(CLOSE, &[3, 232]));
        for size in 1..=frames.len() {
            let (bytes, answers) = decode(&frames, size).unwrap();
            assert_eq!(bytes[..6], *b"*IDN?\n");
            assert_eq!(bytes[6..], [b'x'; 200]);
            assert_eq!(answers.len(), 3);
            assert_eq!(answers[0], *b"\x8a\x04ping");
            assert_eq!(answers[1], [0x8a, 0]);
            assert_eq!(answers[2], [0x88, 2, 3, 232]);
        }
    }

    #[test]
    fn refuses_bad_frames() {
        for bad in [
            // Not masked, an extension, an unknown opcode.
            &[0x82, 1, b'x'][..],
            &[0xc2, 0x81],
            &[0x83, 0x81],
            // A ping that is too long, and one in parts.
            &[0x89, 0xfe],
            &[0x09, 0x81],
        ] {
            assert_eq!(decode(bad, 1), Err(Invalid), "{bad:?}");
        }
        assert_eq!(protocol_error(), [0x88, 2, 3, 0xea]);
    }

    #[test]
    fn makes_messages() {
        for (n, head) in [
            (1, &[0x82, 1][..]),
            (125, &[0x82, 125]),
            (126, &[0x82, 126, 0, 126]),
            (300, &[0x82, 126, 1, 44]),
        ] {
            let mut bytes = vec![7; ROOM + n];
            let at = message(&mut bytes, n as u16);
            assert_eq!(bytes[at..ROOM], *head);
            assert_eq!(bytes[ROOM..], vec![7; n]);
        }
    }
}
