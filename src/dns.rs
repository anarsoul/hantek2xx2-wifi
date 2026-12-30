//! DNS answers: for the setup, where every name is the bridge, and for
//! mDNS, where the bridge has one name.

const HEADER: usize = 12;
const A: u16 = 1;
const ANY: u16 = 255;
const IN: u16 = 1;
/// mDNS: the question asks for an answer to the sender alone; in an answer,
/// that there is no other owner of the name.
const TOP: u16 = 0x8000;
/// The highest bit of the flags: a response.
const RESPONSE: u16 = 0x8000;
const AUTHORITATIVE: u16 = 0x0400;
/// Copied from a question: the kind of the query and "recursion desired".
const FROM_QUERY: u16 = 0x7900;
const RECURSION_AVAILABLE: u16 = 0x0080;
/// The kind of the query, 0 for a usual one.
const OPCODE: u16 = 0x7800;

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

struct Question {
    /// Where its name begins and where it ends with its type and class.
    start: usize,
    end: usize,
    kind: u16,
    class: u16,
}

/// The question at `start`. A name with a pointer is not read: the first
/// question has none.
fn question(packet: &[u8], start: usize) -> Option<Question> {
    let mut at = start;
    loop {
        match *packet.get(at)? {
            0 => break,
            len @ 1..=63 => at += 1 + usize::from(len),
            _ => return None,
        }
    }
    Some(Question {
        start,
        end: at + 5,
        kind: word(packet, at + 1)?,
        class: word(packet, at + 3)?,
    })
}

/// Writes one after the other. `None` once there is no room.
struct Out<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl Out<'_> {
    fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.len + bytes.len();
        self.bytes.get_mut(self.len..end)?.copy_from_slice(bytes);
        self.len = end;
        Some(())
    }

    fn header(&mut self, id: u16, flags: u16, questions: u16, answers: u16) -> Option<()> {
        for word in [id, flags, questions, answers, 0, 0] {
            self.put(&word.to_be_bytes())?;
        }
        Some(())
    }

    /// What follows the name in an answer with an address.
    fn address(&mut self, class: u16, ttl: u32, address: [u8; 4]) -> Option<()> {
        self.put(&A.to_be_bytes())?;
        self.put(&class.to_be_bytes())?;
        self.put(&ttl.to_be_bytes())?;
        self.put(&4u16.to_be_bytes())?;
        self.put(&address)
    }
}

/// Answers a query with `address`, whatever the name is. Any other type than
/// an IPv4 address gets an answer without records. None if there is nothing
/// to answer.
pub fn everything(query: &[u8], address: [u8; 4], reply: &mut [u8]) -> Option<usize> {
    let flags = word(query, 2)?;
    if flags & (RESPONSE | OPCODE) != 0 || word(query, 4)? != 1 {
        return None;
    }
    let question = question(query, HEADER)?;
    let known = matches!(question.kind, A | ANY) && question.class == IN;
    let mut out = Out {
        bytes: reply,
        len: 0,
    };
    out.header(
        word(query, 0)?,
        RESPONSE | AUTHORITATIVE | RECURSION_AVAILABLE | flags & FROM_QUERY,
        1,
        known.into(),
    )?;
    out.put(&query[question.start..question.end])?;
    if known {
        // The name is that of the question.
        out.put(&(0xc000 | HEADER as u16).to_be_bytes())?;
        // Not to be kept once the phone is on another network.
        out.address(IN, 1, address)?;
    }
    Some(out.len)
}

/// Seconds an mDNS answer holds.
const MDNS_TTL: u32 = 120;

/// The mDNS answer that `host`.local is at `address`; also sent without a
/// question, when the address is new.
pub fn announce(host: &str, address: [u8; 4], reply: &mut [u8]) -> Option<usize> {
    let mut out = Out {
        bytes: reply,
        len: 0,
    };
    out.header(0, RESPONSE | AUTHORITATIVE, 0, 1)?;
    for label in [host, "local", ""] {
        out.put(&[label.len() as u8])?;
        out.put(label.as_bytes())?;
    }
    out.address(IN | TOP, MDNS_TTL, address)?;
    Some(out.len)
}

/// Whether an mDNS query asks for the address of `host`.local.
pub fn asks_for(query: &[u8], host: &str) -> bool {
    let asks = || {
        if word(query, 2)? & (RESPONSE | OPCODE) != 0 {
            return None;
        }
        let mut at = HEADER;
        for _ in 0..word(query, 4)? {
            let q = question(query, at)?;
            let mut name = &query[q.start..q.end - 4];
            let same = [host, "local", ""].iter().all(|label| {
                let Some((&len, rest)) = name.split_first() else {
                    return false;
                };
                let (text, rest) = rest.split_at(len.into());
                name = rest;
                text.eq_ignore_ascii_case(label.as_bytes())
            });
            if same && matches!(q.kind, A | ANY) && matches!(q.class & !TOP, IN | ANY) {
                return Some(());
            }
            at = q.end;
        }
        None
    };
    asks().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: [u8; 4] = [192, 168, 4, 1];

    fn query(name: &str, kind: u16, class: u16) -> Vec<u8> {
        let mut q = vec![0x12, 0x34, 0x01, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.') {
            q.push(label.len() as u8);
            q.extend(label.bytes());
        }
        q.push(0);
        q.extend(kind.to_be_bytes());
        q.extend(class.to_be_bytes());
        q
    }

    #[test]
    fn every_name_is_the_bridge() {
        let q = query("connectivitycheck.gstatic.com", A, IN);
        let mut reply = [0; 512];
        let n = everything(&q, ADDRESS, &mut reply).unwrap();
        assert_eq!(
            &reply[..HEADER],
            [0x12, 0x34, 0x85, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]
        );
        assert_eq!(reply[HEADER..q.len()], q[HEADER..]);
        assert_eq!(
            reply[q.len()..n],
            [0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 1, 0, 4, 192, 168, 4, 1]
        );
    }

    #[test]
    fn no_record_for_ipv6() {
        let q = query("example.com", 28, IN);
        let mut reply = [0; 512];
        assert_eq!(everything(&q, ADDRESS, &mut reply), Some(q.len()));
        assert_eq!(word(&reply, 6), Some(0));
    }

    #[test]
    fn broken_ones_get_no_answer() {
        let q = query("example.com", A, IN);
        let mut reply = [0; 512];
        for n in 0..q.len() {
            assert_eq!(everything(&q[..n], ADDRESS, &mut reply), None);
            assert!(!asks_for(&q[..n], "example"));
        }
        assert_eq!(everything(&q, ADDRESS, &mut [0; 20]), None);
        let mut response = q.clone();
        response[2] |= 0x80;
        assert_eq!(everything(&response, ADDRESS, &mut reply), None);
    }

    #[test]
    fn knows_its_mdns_name() {
        assert!(asks_for(&query("hantek-12ab.local", A, IN), "hantek-12ab"));
        assert!(asks_for(
            &query("Hantek-12AB.LOCAL", ANY, IN | TOP),
            "hantek-12ab"
        ));
        for (name, kind) in [
            ("hantek-12ac.local", A),
            ("hantek-12ab.local", 28),
            ("hantek-12ab", A),
            ("x.hantek-12ab.local", A),
            ("hantek-12ab.local.x", A),
        ] {
            assert!(!asks_for(&query(name, kind, IN), "hantek-12ab"), "{name}");
        }
    }

    #[test]
    fn finds_a_second_question() {
        let mut q = query("other.local", A, IN);
        q[5] = 2;
        q.extend(&query("hantek-12ab.local", A, IN)[HEADER..]);
        assert!(asks_for(&q, "hantek-12ab"));
    }

    #[test]
    fn announces() {
        let mut reply = [0; 128];
        let n = announce("ab", ADDRESS, &mut reply).unwrap();
        let mut expected = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        expected.extend(b"\x02ab\x05local\x00");
        expected.extend([0, 1, 0x80, 1, 0, 0, 0, 120, 0, 4, 192, 168, 4, 1]);
        assert_eq!(reply[..n], expected);
    }
}
