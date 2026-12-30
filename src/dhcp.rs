//! A DHCP server for the few phones and computers at the setup.

/// Clients that can have an address at the same time. The oldest one loses
/// its address to a new one.
const CLIENTS: usize = 8;
/// The last byte of the first address; the bridge is at 1.
const FIRST: u8 = 10;
const LEASE: u32 = 3600;

const OPTIONS: usize = 240;
const COOKIE: [u8; 4] = [99, 130, 83, 99];

const DISCOVER: u8 = 1;
const OFFER: u8 = 2;
const REQUEST: u8 = 3;
const ACK: u8 = 5;
const NAK: u8 = 6;

/// Bytes of a reply. Some clients drop one that is shorter than 300.
pub const REPLY: usize = 300;

type Mac = [u8; 6];

pub struct Server {
    /// The address of the bridge, with a mask of 24 bits.
    address: [u8; 4],
    clients: [Option<Mac>; CLIENTS],
    /// The next one to give away once all are taken.
    next: usize,
}

/// The value of an option.
fn option(options: &[u8], wanted: u8) -> Option<&[u8]> {
    let mut rest = options;
    loop {
        match rest {
            [0, after @ ..] => rest = after,
            [255, ..] | [] | [_] => return None,
            [code, len, after @ ..] => {
                let (value, after) = after.split_at_checked(usize::from(*len))?;
                if *code == wanted {
                    return Some(value);
                }
                rest = after;
            }
        }
    }
}

impl Server {
    pub const fn new(address: [u8; 4]) -> Self {
        Server {
            address,
            clients: [None; CLIENTS],
            next: 0,
        }
    }

    fn lease(&mut self, mac: Mac) -> [u8; 4] {
        let known = self.clients.iter().position(|c| *c == Some(mac));
        let free = || self.clients.iter().position(Option::is_none);
        let i = known.or_else(free).unwrap_or_else(|| {
            let i = self.next;
            self.next = (i + 1) % CLIENTS;
            i
        });
        self.clients[i] = Some(mac);
        let [a, b, c, _] = self.address;
        [a, b, c, FIRST + i as u8]
    }

    /// The reply to a packet of a client, to be sent to everybody. None if
    /// there is nothing to say.
    pub fn answer(&mut self, packet: &[u8]) -> Option<[u8; REPLY]> {
        // A request over Ethernet, not through a relay.
        if packet.len() < OPTIONS || packet[..3] != [1, 1, 6] || packet[236..240] != COOKIE {
            return None;
        }
        let options = &packet[OPTIONS..];
        let mac: Mac = packet[28..34].try_into().ok()?;
        let kind = *option(options, 53)?.first()?;
        let chosen = option(options, 54);
        if chosen.is_some_and(|server| server != self.address) {
            return None;
        }
        let (kind, address) = match kind {
            DISCOVER => (OFFER, self.lease(mac)),
            REQUEST => {
                let address = self.lease(mac);
                // A client that renews has it in `ciaddr`.
                let wanted = option(options, 50).unwrap_or(&packet[12..16]);
                if wanted == address {
                    (ACK, address)
                } else {
                    (NAK, [0; 4])
                }
            }
            _ => return None,
        };

        let mut reply = [0; REPLY];
        reply[..3].copy_from_slice(&[2, 1, 6]);
        reply[4..8].copy_from_slice(&packet[4..8]);
        reply[10..12].copy_from_slice(&packet[10..12]);
        reply[16..20].copy_from_slice(&address);
        reply[28..34].copy_from_slice(&mac);
        reply[236..240].copy_from_slice(&COOKIE);
        let mut at = OPTIONS;
        let mut put = |code: u8, value: &[u8]| {
            reply[at] = code;
            reply[at + 1] = value.len() as u8;
            reply[at + 2..at + 2 + value.len()].copy_from_slice(value);
            at += 2 + value.len();
        };
        put(53, &[kind]);
        put(54, &self.address);
        if kind != NAK {
            put(51, &LEASE.to_be_bytes());
            put(1, &[255, 255, 255, 0]);
            put(3, &self.address);
            put(6, &self.address);
        }
        reply[at] = 255;
        Some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: [u8; 4] = [192, 168, 4, 1];

    fn packet(mac: u8, kind: u8, more: &[u8]) -> Vec<u8> {
        let mut p = vec![0; OPTIONS];
        p[..3].copy_from_slice(&[1, 1, 6]);
        p[4..8].copy_from_slice(&[1, 2, 3, 4]);
        p[28..34].copy_from_slice(&[2, 0, 0, 0, 0, mac]);
        p[236..240].copy_from_slice(&COOKIE);
        p.extend([0, 53, 1, kind]);
        p.extend(more);
        p.push(255);
        p
    }

    fn kind(reply: &[u8]) -> u8 {
        option(&reply[OPTIONS..], 53).unwrap()[0]
    }

    #[test]
    fn offers_and_confirms() {
        let mut server = Server::new(ADDRESS);
        let offer = server.answer(&packet(1, DISCOVER, &[])).unwrap();
        assert_eq!(kind(&offer), OFFER);
        assert_eq!(offer[4..8], [1, 2, 3, 4]);
        assert_eq!(offer[16..20], [192, 168, 4, 10]);
        assert_eq!(option(&offer[OPTIONS..], 3).unwrap(), ADDRESS);
        assert_eq!(option(&offer[OPTIONS..], 6).unwrap(), ADDRESS);

        let request = [50, 4, 192, 168, 4, 10, 54, 4, 192, 168, 4, 1];
        let ack = server.answer(&packet(1, REQUEST, &request)).unwrap();
        assert_eq!(kind(&ack), ACK);
        assert_eq!(ack[16..20], [192, 168, 4, 10]);
    }

    #[test]
    fn refuses_an_address_of_another_network() {
        let mut server = Server::new(ADDRESS);
        let request = [50, 4, 10, 0, 0, 7];
        let nak = server.answer(&packet(1, REQUEST, &request)).unwrap();
        assert_eq!(kind(&nak), NAK);
        assert_eq!(nak[16..20], [0; 4]);
    }

    #[test]
    fn renews() {
        let mut server = Server::new(ADDRESS);
        server.answer(&packet(1, DISCOVER, &[]));
        let mut renew = packet(1, REQUEST, &[]);
        renew[12..16].copy_from_slice(&[192, 168, 4, 10]);
        assert_eq!(kind(&server.answer(&renew).unwrap()), ACK);
    }

    #[test]
    fn leaves_other_servers_alone() {
        let mut server = Server::new(ADDRESS);
        let request = [50, 4, 192, 168, 4, 10, 54, 4, 192, 168, 4, 2];
        assert!(server.answer(&packet(1, REQUEST, &request)).is_none());
    }

    #[test]
    fn a_new_client_takes_the_oldest_address() {
        let mut server = Server::new(ADDRESS);
        let mut last = |mac| server.answer(&packet(mac, DISCOVER, &[])).unwrap()[19];
        for i in 0..CLIENTS as u8 {
            assert_eq!(last(i), FIRST + i);
        }
        assert_eq!(last(3), FIRST + 3);
        assert_eq!(last(100), FIRST);
        assert_eq!(last(101), FIRST + 1);
    }

    #[test]
    fn broken_ones_get_no_answer() {
        let mut server = Server::new(ADDRESS);
        let whole = packet(1, DISCOVER, &[]);
        for n in 0..OPTIONS + 4 {
            assert!(server.answer(&whole[..n]).is_none());
        }
        assert!(server.answer(&packet(1, 7, &[])).is_none());
    }
}
