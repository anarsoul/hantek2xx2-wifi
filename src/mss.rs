//! Shorter TCP segments: the other side is made to say that it takes no more
//! than so many bytes in one, as routers do ("MSS clamping").

const ETHERNET: usize = 14;
const TCP: u8 = 6;
const SYN: u8 = 0x02;

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

/// Lowers the segment size in a received Ethernet frame that opens a TCP
/// connection over IPv4. Any other frame, and one that names no size, stays
/// as it is.
pub fn clamp(frame: &mut [u8], most: u16) {
    if frame.len() < ETHERNET + 20 || word(frame, 12) != 0x0800 {
        return;
    }
    let ip = &mut frame[ETHERNET..];
    let start = usize::from(ip[0] & 0xf) * 4;
    // Not a later part of a packet that was cut.
    if ip[0] >> 4 != 4 || ip[9] != TCP || word(ip, 6) & 0x1fff != 0 {
        return;
    }
    let Some(tcp) = ip.get_mut(start..).filter(|tcp| tcp.len() >= 20) else {
        return;
    };
    let end = usize::from(tcp[12] >> 4) * 4;
    if tcp[13] & SYN == 0 || end > tcp.len() {
        return;
    }
    let mut at = 20;
    while at + 4 <= end {
        match (tcp[at], usize::from(tcp[at + 1])) {
            (0, _) => return,
            (1, _) => at += 1,
            (2, 4) => {
                let old = word(tcp, at + 2);
                if old > most {
                    tcp[at + 2..at + 4].copy_from_slice(&most.to_be_bytes());
                    let sum = checksum(word(tcp, 16), old, most, at % 2 == 1);
                    tcp[16..18].copy_from_slice(&sum.to_be_bytes());
                }
                return;
            }
            (_, len) if len >= 2 => at += len,
            _ => return,
        }
    }
}

/// The checksum after a word changed (RFC 1624). `odd`: the word is not at
/// an even place.
fn checksum(sum: u16, old: u16, new: u16, odd: bool) -> u16 {
    let place = |word: u16| if odd { word.swap_bytes() } else { word };
    let mut total = u32::from(!sum) + u32::from(!place(old)) + u32::from(place(new));
    while total > 0xffff {
        total = (total & 0xffff) + (total >> 16);
    }
    !(total as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sum over the TCP part, without the addresses: they do not change.
    fn sum(tcp: &[u8]) -> u16 {
        let mut total: u32 = tcp
            .chunks(2)
            .map(|c| u32::from(c[0]) << 8 | u32::from(*c.get(1).unwrap_or(&0)))
            .sum();
        while total > 0xffff {
            total = (total & 0xffff) + (total >> 16);
        }
        total as u16
    }

    fn frame(flags: u8, options: &[u8]) -> Vec<u8> {
        assert_eq!(options.len() % 4, 0);
        let mut f = vec![0; ETHERNET];
        f[12] = 8;
        let mut ip = vec![0; 20];
        ip[0] = 0x45;
        ip[9] = TCP;
        f.extend(ip);
        let mut tcp = vec![0; 20];
        tcp[0..4].copy_from_slice(&[0xc3, 0x51, 0x13, 0xa1]);
        tcp[12] = ((20 + options.len()) as u8 / 4) << 4;
        tcp[13] = flags;
        tcp.extend(options);
        let s = !sum(&tcp);
        tcp[16..18].copy_from_slice(&s.to_be_bytes());
        f.extend(tcp);
        f
    }

    #[test]
    fn lowers_the_size_and_keeps_the_checksum() {
        for options in [
            &[2, 4, 0x05, 0xb4, 4, 2, 1, 1][..],
            &[1, 2, 4, 0x05, 0xb4, 1, 1, 0][..],
        ] {
            let mut f = frame(SYN, options);
            clamp(&mut f, 210);
            let tcp = &f[ETHERNET + 20..];
            let at = 20 + options.iter().position(|&b| b == 2).unwrap();
            assert_eq!(word(tcp, at + 2), 210);
            assert_eq!(sum(tcp), 0xffff);
        }
    }

    #[test]
    fn leaves_the_others() {
        let mss = [2, 4, 0x05, 0xb4];
        let small = [2, 4, 0, 100];
        for whole in [
            frame(0x10, &mss),
            frame(SYN, &small),
            frame(SYN, &[]),
            frame(SYN, &[8, 0, 0, 0]),
            frame(SYN, &[0, 2, 4, 5]),
        ] {
            let mut f = whole.clone();
            clamp(&mut f, 210);
            assert_eq!(f, whole);
        }
        let whole = frame(SYN, &mss);
        for n in 0..whole.len() {
            let mut f = whole[..n].to_vec();
            clamp(&mut f, 210);
            assert_eq!(f, whole[..n]);
        }
    }
}
