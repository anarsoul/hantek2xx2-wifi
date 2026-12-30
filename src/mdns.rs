//! Answers for the name of the bridge, `hantek-XXXX.local`.

use core::net::Ipv4Addr;

use bridge::dns;
use embassy_futures::select::{Either, select};
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{IpEndpoint, Stack};
use embassy_time::{Duration, Timer};

use crate::wifi::Name;

const PORT: u16 = 5353;
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

#[embassy_executor::task]
pub async fn run(stack: Stack<'static>, host: Name) {
    let mut rx_meta = [PacketMetadata::EMPTY; 4];
    let mut tx_meta = [PacketMetadata::EMPTY; 2];
    let (mut rx, mut tx) = ([0; 2048], [0; 512]);
    let mut socket = UdpSocket::new(stack, &mut rx_meta, &mut rx, &mut tx_meta, &mut tx);
    socket.bind(PORT).expect("a free port");
    // As the mDNS standard asks for.
    socket.set_hop_limit(Some(255));
    if let Err(e) = stack.join_multicast_group(GROUP) {
        log::error!("mdns: {e:?}");
    }

    let group = IpEndpoint::new(GROUP.into(), PORT);
    let (mut query, mut reply) = ([0; 1500], [0; 512]);
    loop {
        stack.wait_config_up().await;
        let Some(config) = stack.config_v4() else {
            continue;
        };
        let address = config.address.address().octets();
        // Twice, a second apart: what others kept is replaced by it.
        for _ in 0..2 {
            if let Some(n) = dns::announce(&host, address, &mut reply) {
                let _ = socket.send_to(&reply[..n], group).await;
            }
            Timer::after(Duration::from_secs(1)).await;
        }
        loop {
            let received = select(stack.wait_config_down(), socket.recv_from(&mut query));
            let (n, from) = match received.await {
                Either::First(()) => break,
                Either::Second(Ok(received)) => received,
                Either::Second(Err(_)) => continue,
            };
            let query = &query[..n];
            if !dns::asks_for(query, &host) {
                continue;
            }
            // A program that is not a full mDNS one asks from another port
            // and wants a usual DNS answer.
            let (n, to) = if from.endpoint.port == PORT {
                (dns::announce(&host, address, &mut reply), group)
            } else {
                (dns::everything(query, address, &mut reply), from.endpoint)
            };
            if let Some(n) = n {
                let _ = socket.send_to(&reply[..n], to).await;
            }
        }
    }
}
