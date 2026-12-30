//! The setup: an open access point, where every name leads to a page that
//! asks for the WiFi network.

use alloc::string::String;
use core::net::Ipv4Addr;
use core::sync::atomic::{AtomicU32, Ordering};

use bridge::http::{self, Parsed};
use bridge::network::{Found, Invalid, List, Network, PASSWORD, SSID};
use bridge::{dhcp, dns, page};
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_net::tcp::TcpSocket;
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{Config, IpEndpoint, Ipv4Cidr, Stack, StaticConfigV4};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_io_async::Write;
use esp_hal::peripherals::WIFI;
use esp_radio::wifi::ap::AccessPointConfig;
use esp_radio::wifi::scan::{ScanConfig, ScanTypeConfig};
use esp_radio::wifi::sta::StationConfig;
use esp_radio::wifi::{
    self as radio, AuthenticationMethod, ControllerConfig, Interface, WifiController,
};

use crate::mode::{Mode, restart};
use crate::store::Store;
use crate::wifi::{self, Name};

const ADDRESS: Ipv4Addr = Ipv4Addr::new(192, 168, 4, 1);
/// Browsers open several connections at once.
const PAGES: usize = 3;
/// Bytes of a request at the most: some phones send long heads.
const REQUEST: usize = 4096;
/// How long a browser may take for a request and for the reply.
const PATIENCE: Duration = Duration::from_secs(10);
const SCAN_PATIENCE: Duration = Duration::from_secs(8);
/// Without a client for so long the board goes back to the saved network.
const IDLE: Duration = Duration::from_secs(5 * 60);

static NETWORKS: Mutex<CriticalSectionRawMutex, List> = Mutex::new(List::new());
static SCAN: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static SCANNED: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static SAVED: Signal<CriticalSectionRawMutex, ()> = Signal::new();
pub type Shared = Mutex<CriticalSectionRawMutex, Store>;

/// When a client was last heard, in seconds since the start.
static HEARD: AtomicU32 = AtomicU32::new(0);

fn heard() {
    HEARD.store(Instant::now().as_secs() as u32, Ordering::Relaxed);
}

async fn scan(controller: &mut WifiController<'static>) {
    // The default of 20 ms on a channel misses most networks.
    let time = esp_hal::time::Duration::from_millis(120);
    let active = ScanTypeConfig::Active {
        min: time,
        max: time,
    };
    let config = ScanConfig::default().with_scan_type(active);
    match controller.scan_async(&config).await {
        Ok(found) => {
            let mut list = List::new();
            for ap in found {
                // A name that is not UTF-8 cannot be typed either.
                let name = ap.ssid.as_str();
                if name.len() == ap.ssid.len()
                    && let Ok(ssid) = name.try_into()
                {
                    list.add(Found {
                        ssid,
                        signal: ap.signal_strength,
                        open: ap.auth_method == Some(AuthenticationMethod::None),
                    });
                }
            }
            log::info!("setup: {} networks", list.iter().count());
            *NETWORKS.lock().await = list;
        }
        Err(e) => log::warn!("setup: scan: {e:?}"),
    }
}

#[embassy_executor::task]
async fn give_addresses(stack: Stack<'static>) {
    let mut rx_meta = [PacketMetadata::EMPTY; 4];
    let mut tx_meta = [PacketMetadata::EMPTY; 2];
    let (mut rx, mut tx) = ([0; 2048], [0; 1024]);
    let mut socket = UdpSocket::new(stack, &mut rx_meta, &mut rx, &mut tx_meta, &mut tx);
    socket.bind(67).expect("a free port");
    let everybody = IpEndpoint::new(Ipv4Addr::BROADCAST.into(), 68);
    let mut server = dhcp::Server::new(ADDRESS.octets());
    let mut packet = [0; 1500];
    loop {
        let Ok((n, _)) = socket.recv_from(&mut packet).await else {
            continue;
        };
        heard();
        if let Some(reply) = server.answer(&packet[..n])
            && let Err(e) = socket.send_to(&reply, everybody).await
        {
            log::warn!("setup: dhcp: {e:?}");
        }
    }
}

#[embassy_executor::task]
async fn give_names(stack: Stack<'static>) {
    let mut rx_meta = [PacketMetadata::EMPTY; 8];
    let mut tx_meta = [PacketMetadata::EMPTY; 4];
    let (mut rx, mut tx) = ([0; 2048], [0; 1024]);
    let mut socket = UdpSocket::new(stack, &mut rx_meta, &mut rx, &mut tx_meta, &mut tx);
    socket.bind(53).expect("a free port");
    let (mut query, mut reply) = ([0; 512], [0; 512]);
    loop {
        let Ok((n, from)) = socket.recv_from(&mut query).await else {
            continue;
        };
        heard();
        if let Some(n) = dns::everything(&query[..n], ADDRESS.octets(), &mut reply) {
            let _ = socket.send_to(&reply[..n], from.endpoint).await;
        }
    }
}

/// What to reply to a request.
enum Reply {
    Page(String),
    /// To the form. Phones take that for the sign that there is a page to
    /// show.
    Redirect,
    Saved(String),
    Refused,
}

async fn save(form: &[u8], store: &Shared, host: &str) -> Reply {
    let mut text = String::new();
    // A name that was typed goes before one that was chosen.
    let typed = http::field::<SSID>(form, "ssid");
    let ssid = match typed {
        Some(name) if !name.is_empty() => Some(name),
        Some(_) => http::field::<SSID>(form, "found"),
        None => None,
    };
    let network = match (ssid, http::field::<PASSWORD>(form, "password")) {
        (None, _) => Err(Invalid::Ssid),
        (_, None) => Err(Invalid::Password),
        (Some(ssid), Some(password)) => Network::new(&ssid, &password),
    };
    match network {
        Ok(network) => {
            if store.lock().await.save(&network).await {
                log::info!("setup: saved {:?}", network.ssid);
                let _ = page::saved(&mut text, host, &network.ssid);
                Reply::Saved(text)
            } else {
                let _ = page::failed(&mut text);
                Reply::Page(text)
            }
        }
        Err(wrong) => {
            let _ = page::form(&mut text, host, &*NETWORKS.lock().await, Some(wrong));
            Reply::Page(text)
        }
    }
}

/// Reads a request and makes the reply. None if the browser is gone.
async fn answer(
    socket: &mut TcpSocket<'_>,
    bytes: &mut [u8],
    store: &Shared,
    host: &str,
) -> Option<Reply> {
    let mut n = 0;
    loop {
        match http::parse(&bytes[..n]) {
            Parsed::Bad => return Some(Reply::Refused),
            Parsed::Head(request) if request.body.len() >= request.length => {
                let form = &request.body[..request.length];
                return Some(match (request.method, request.path) {
                    ("GET", "/") => {
                        let mut text = String::new();
                        let _ = page::form(&mut text, host, &*NETWORKS.lock().await, None);
                        Reply::Page(text)
                    }
                    ("POST", "/save") => save(form, store, host).await,
                    ("GET", "/scan") => {
                        SCANNED.reset();
                        SCAN.signal(());
                        let _ = with_timeout(SCAN_PATIENCE, SCANNED.wait()).await;
                        Reply::Redirect
                    }
                    ("GET", _) => Reply::Redirect,
                    _ => Reply::Refused,
                });
            }
            Parsed::Head(_) | Parsed::More => {}
        }
        if n == bytes.len() {
            return Some(Reply::Refused);
        }
        match socket.read(&mut bytes[n..]).await {
            Ok(0) | Err(_) => return None,
            Ok(read) => n += read,
        }
    }
}

async fn write(socket: &mut TcpSocket<'_>, reply: &Reply) -> Result<(), embassy_net::tcp::Error> {
    let (status, text) = match reply {
        Reply::Page(text) | Reply::Saved(text) => ("200 OK", text.as_str()),
        Reply::Redirect => ("302 Found\r\nLocation: http://192.168.4.1/", ""),
        Reply::Refused => ("400 Bad Request", ""),
    };
    let head = alloc::format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        text.len()
    );
    socket.write_all(head.as_bytes()).await?;
    socket.write_all(text.as_bytes()).await?;
    socket.flush().await
}

#[embassy_executor::task(pool_size = PAGES)]
async fn give_pages(stack: Stack<'static>, store: &'static Shared, host: Name) {
    let (mut rx, mut tx) = ([0; 1024], [0; 2048]);
    let mut bytes = [0; REQUEST];
    loop {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        socket.set_timeout(Some(PATIENCE));
        if socket.accept(80).await.is_err() {
            continue;
        }
        heard();
        if let Some(reply) = answer(&mut socket, &mut bytes, store, &host).await {
            let _ = write(&mut socket, &reply).await;
            if let Reply::Saved(_) = reply {
                SAVED.signal(());
            }
        }
        socket.close();
        let _ = with_timeout(Duration::from_secs(1), socket.flush()).await;
        socket.abort();
        let _ = with_timeout(Duration::from_secs(1), socket.flush()).await;
    }
}

/// Runs the setup until a network is saved, or nobody comes and there is one
/// from before (`saved`).
pub async fn run(
    spawner: Spawner,
    wifi: WIFI<'static>,
    store: &'static Shared,
    host: Name,
    saved: bool,
) -> ! {
    // `Hantek-12AB`.
    let mut ssid = host.clone();
    ssid.as_mut_str()[..1].make_ascii_uppercase();
    ssid.as_mut_str()[6..].make_ascii_uppercase();

    // A station too, only for the scan.
    let config = radio::Config::AccessPointStation(
        StationConfig::default(),
        AccessPointConfig::default().with_ssid(ssid.as_str().try_into().expect("a short name")),
    );
    let config = ControllerConfig::default().with_initial_config(config);
    let mut controller = WifiController::new(wifi, config).expect("the radio");
    wifi::limit_power(&mut controller);
    let config = Config::ipv4_static(StaticConfigV4 {
        address: Ipv4Cidr::new(ADDRESS, 24),
        gateway: None,
        dns_servers: Default::default(),
    });
    let (stack, runner) = wifi::stack(Interface::access_point(), config);
    spawner.spawn(wifi::run_stack(runner).unwrap());
    scan(&mut controller).await;
    spawner.spawn(give_addresses(stack).unwrap());
    spawner.spawn(give_names(stack).unwrap());
    for _ in 0..PAGES {
        spawner.spawn(give_pages(stack, store, host.clone()).unwrap());
    }
    log::info!("setup: access point {ssid}, http://{ADDRESS}/");

    loop {
        let events = select(SAVED.wait(), SCAN.wait());
        match with_timeout(Duration::from_secs(1), events).await {
            Ok(Either::First(())) => {
                // For the page to arrive.
                Timer::after(Duration::from_secs(2)).await;
                restart(Mode::Bridge);
            }
            Ok(Either::Second(())) => {
                scan(&mut controller).await;
                SCANNED.signal(());
            }
            Err(_) => {}
        }
        let silent = Instant::now().as_secs() as u32 - HEARD.load(Ordering::Relaxed);
        if saved && u64::from(silent) >= IDLE.as_secs() {
            log::info!("setup: nobody came, back to the saved network");
            Timer::after(Duration::from_millis(20)).await;
            restart(Mode::Bridge);
        }
    }
}
