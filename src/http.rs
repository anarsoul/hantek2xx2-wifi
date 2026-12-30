//! As much of HTTP as the setup page needs.

use heapless::String;

#[derive(Debug, PartialEq, Eq)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Without the query.
    pub path: &'a str,
    /// What there is of the body so far.
    pub body: &'a [u8],
    /// Bytes of the whole body.
    pub length: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed<'a> {
    /// The head is not complete.
    More,
    Bad,
    Head(Request<'a>),
}

/// Reads the head of a request from the bytes that came so far.
pub fn parse(bytes: &[u8]) -> Parsed<'_> {
    let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Parsed::More;
    };
    let Ok(head) = core::str::from_utf8(&bytes[..end]) else {
        return Parsed::Bad;
    };
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(_)) = (first.next(), first.next(), first.next()) else {
        return Parsed::Bad;
    };
    let mut length = 0;
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        if name.eq_ignore_ascii_case("content-length") {
            let Ok(n) = value.trim().parse() else {
                return Parsed::Bad;
            };
            length = n;
        }
    }
    Parsed::Head(Request {
        method,
        path: target.split('?').next().unwrap_or(target),
        body: &bytes[end + 4..],
        length,
    })
}

/// A field of a form (`application/x-www-form-urlencoded`). None if it is
/// not there, is longer than `N` bytes or is not UTF-8.
pub fn field<const N: usize>(form: &[u8], name: &str) -> Option<String<N>> {
    let mut fields = form.split(|&b| b == b'&');
    let value = fields.find_map(|f| f.strip_prefix(name.as_bytes())?.strip_prefix(b"="))?;
    let mut bytes = heapless::Vec::<u8, N>::new();
    let mut rest = value;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        let byte = match byte {
            b'+' => b' ',
            b'%' => {
                let (digits, after) = rest.split_at_checked(2)?;
                rest = after;
                let digit = |d: u8| char::from(d).to_digit(16);
                (digit(digits[0])? << 4 | digit(digits[1])?) as u8
            }
            byte => byte,
        };
        bytes.push(byte).ok()?;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_request() {
        let bytes = b"POST /save?x=1 HTTP/1.1\r\nHost: a\r\ncontent-length: 7\r\n\r\nssid=a";
        assert_eq!(
            parse(bytes),
            Parsed::Head(Request {
                method: "POST",
                path: "/save",
                body: b"ssid=a",
                length: 7,
            })
        );
        for n in 0..bytes.len() - 6 {
            assert_eq!(parse(&bytes[..n]), Parsed::More);
        }
    }

    #[test]
    fn refuses_a_bad_one() {
        assert_eq!(parse(b"GET /\r\n\r\n"), Parsed::Bad);
        assert_eq!(parse(b"\xff / HTTP/1.1\r\n\r\n"), Parsed::Bad);
        let bytes = b"GET / HTTP/1.1\r\nContent-Length: -1\r\n\r\n";
        assert_eq!(parse(bytes), Parsed::Bad);
    }

    #[test]
    fn reads_fields() {
        let form = b"xssid=no&ssid=My+caf%C3%A9%26%3d&password=a%2Bb%25&empty=";
        assert_eq!(field::<32>(form, "ssid").unwrap(), "My café&=");
        assert_eq!(field::<32>(form, "password").unwrap(), "a+b%");
        assert_eq!(field::<32>(form, "empty").unwrap(), "");
        assert_eq!(field::<32>(form, "other"), None);
    }

    #[test]
    fn refuses_bad_fields() {
        assert_eq!(field::<32>(b"a=%4", "a"), None);
        assert_eq!(field::<32>(b"a=%zz", "a"), None);
        assert_eq!(field::<32>(b"a=%+1", "a"), None);
        assert_eq!(field::<32>(b"a=%ff", "a"), None);
        assert_eq!(field::<2>(b"a=123", "a"), None);
    }
}
