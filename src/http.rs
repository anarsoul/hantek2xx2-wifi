//! As much of HTTP as the pages need.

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
    /// The name or the address that the browser went to.
    pub host: Option<&'a str>,
    /// The site whose page made the request; a browser always tells it in a
    /// `POST` to another site.
    pub origin: Option<&'a str>,
    pub authorization: Option<&'a str>,
    /// The three of a WebSocket, see `websocket.rs`.
    pub upgrade: Option<&'a str>,
    pub key: Option<&'a str>,
    pub version: Option<&'a str>,
}

/// Domains that a network at home may add to the name of the bridge. Nobody
/// can have a site in one of them.
const DOMAINS: [&str; 7] = [
    "",
    ".local",
    ".lan",
    ".home",
    ".home.arpa",
    ".internal",
    ".localdomain",
];

/// Whether `authority`, a name with or without a port, is the bridge.
fn is_own(authority: &str, name: &str, address: [u8; 4]) -> bool {
    let given = match authority.rsplit_once(':') {
        Some((given, port)) if port.bytes().all(|b| b.is_ascii_digit()) => given,
        _ => authority,
    };
    if given.parse() == Ok(core::net::Ipv4Addr::from(address)) {
        return true;
    }
    let given = given.strip_suffix('.').unwrap_or(given);
    given
        .split_at_checked(name.len())
        .is_some_and(|(n, domain)| {
            n.eq_ignore_ascii_case(name) && DOMAINS.iter().any(|d| domain.eq_ignore_ascii_case(d))
        })
}

impl Request<'_> {
    /// Whether the request is from a page of the bridge itself, or from no
    /// page at all as with curl. Otherwise any site could have the browser
    /// of a visitor turn the bridge off.
    pub fn is_from_here(&self, name: &str, address: [u8; 4]) -> bool {
        let own = |authority| is_own(authority, name, address);
        self.host.is_none_or(own)
            && self
                .origin
                .is_none_or(|o| o.strip_prefix("http://").is_some_and(own))
    }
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
    let (mut host, mut origin, mut authorization) = (None, None, None);
    let (mut upgrade, mut key, mut version) = (None, None, None);
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        if name.eq_ignore_ascii_case("content-length") {
            let Ok(n) = value.trim().parse() else {
                return Parsed::Bad;
            };
            length = n;
        } else if name.eq_ignore_ascii_case("host") {
            host = Some(value.trim());
        } else if name.eq_ignore_ascii_case("origin") {
            origin = Some(value.trim());
        } else if name.eq_ignore_ascii_case("authorization") {
            authorization = Some(value.trim());
        } else if name.eq_ignore_ascii_case("upgrade") {
            upgrade = Some(value.trim());
        } else if name.eq_ignore_ascii_case("sec-websocket-key") {
            key = Some(value.trim());
        } else if name.eq_ignore_ascii_case("sec-websocket-version") {
            version = Some(value.trim());
        }
    }
    Parsed::Head(Request {
        method,
        path: target.split('?').next().unwrap_or(target),
        body: &bytes[end + 4..],
        length,
        host,
        origin,
        authorization,
        upgrade,
        key,
        version,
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
                host: Some("a"),
                origin: None,
                authorization: None,
                upgrade: None,
                key: None,
                version: None,
            })
        );
        for n in 0..bytes.len() - 6 {
            assert_eq!(parse(&bytes[..n]), Parsed::More);
        }
    }

    fn from_here(host: Option<&str>, origin: Option<&str>) -> bool {
        let request = Request {
            method: "POST",
            path: "/",
            body: b"",
            length: 0,
            host,
            origin,
            authorization: None,
            upgrade: None,
            key: None,
            version: None,
        };
        request.is_from_here("hantek-12ab", [10, 0, 0, 7])
    }

    #[test]
    fn knows_its_own_pages() {
        for name in [
            "10.0.0.7",
            "10.0.0.7:80",
            "hantek-12ab",
            "Hantek-12AB.local",
            "hantek-12ab.local.",
            "hantek-12ab.home.arpa:80",
        ] {
            assert!(from_here(Some(name), None), "{name}");
            let origin = format!("http://{name}");
            assert!(from_here(Some(name), Some(&origin)), "{name}");
        }
        assert!(from_here(None, None));
    }

    #[test]
    fn refuses_other_sites() {
        let own = Some("10.0.0.7");
        for origin in [
            "null",
            "",
            "http://example.com",
            "https://10.0.0.7",
            "http://10.0.0.70",
            "http://10.0.0.7.example.com",
            "http://hantek-12ab.example.com",
            "http://hantek-12abc",
        ] {
            assert!(!from_here(own, Some(origin)), "{origin}");
        }
        // A name of another site that leads to the address of the bridge.
        assert!(!from_here(Some("example.com"), Some("http://example.com")));
    }

    #[test]
    fn reads_the_headers() {
        let bytes = b"POST / HTTP/1.1\r\nHOST: h\r\nOrigin: http://h\r\n\
            Authorization: Bearer a:b\r\n\r\n";
        let Parsed::Head(request) = parse(bytes) else {
            panic!();
        };
        assert_eq!(request.host, Some("h"));
        assert_eq!(request.origin, Some("http://h"));
        assert_eq!(request.authorization, Some("Bearer a:b"));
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
