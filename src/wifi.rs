//! The WiFi as a station, and what both modes need for the network.

use core::sync::atomic::{AtomicI8, Ordering};

use bridge::network::Network;
use bridge::page::Point;
use bridge::status::Wifi;
use embassy_futures::select::{Either3, select3};
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{Config, ConfigV4, DhcpConfig, Runner, Stack, StackResources};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Duration, Timer};
use esp_hal::efuse::base_mac_address;
use esp_hal::peripherals::WIFI;
use esp_hal::rng::Rng;
use esp_radio::wifi::scan::{ScanConfig, ScanTypeConfig};
use esp_radio::wifi::sta::{ScanMethod, StationConfig};
use esp_radio::wifi::{
    self as radio, AuthenticationMethodConfig, ControllerConfig, Interface, PowerSaveMode,
    WifiController,
};
use static_cell::StaticCell;

use crate::net::Radio;
use crate::store::Shared;
use crate::{led, ota, tcp};

/// Two programs, three of HTTP, mDNS, DHCP and one to spare; for the setup
/// three of HTTP, DHCP and DNS.
pub const SOCKETS: usize = 8;
/// The time between two tries to connect.
const RETRY: Duration = Duration::from_secs(3);
/// Between the connection and DHCP. The driver says that it is connected
/// before it can send, so a request sent at once is lost, and the next one
/// follows only 10 s later.
const SETTLE: Duration = Duration::from_millis(500);
/// Any port that nothing else uses, for `start_dhcp`.
const WAKE_PORT: u16 = 12346;

/// The power of the transmitter in 0.25 dBm: 7 dBm.
/// The driver knows only some levels: 8, 20, 28, 34, 44 and up to 80.
/// With its antenna soldered on the wrong way round, the SuperMini was not
/// heard at 34 (8.5 dBm) and more, see `PLAN.md`.
const POWER: i8 = 28;

/// To be called once the radio runs.
pub fn limit_power(controller: &mut WifiController<'static>) {
    if let Err(e) = controller.set_max_tx_power(POWER) {
        log::error!("wifi: power: {e:?}");
    }
}

/// How often the strength of the signal is read.
const SIGNAL_PERIOD: Duration = Duration::from_secs(3);
/// In dBm; 0 while it is not known.
static SIGNAL: AtomicI8 = AtomicI8::new(0);

/// How strong the network is received, in dBm.
pub fn signal() -> Option<i8> {
    Some(SIGNAL.load(Ordering::Relaxed)).filter(|&dbm| dbm != 0)
}

/// The access point, while there is one.
static POINT: Mutex<CriticalSectionRawMutex, Option<Point>> = Mutex::new(None);

/// The access point that the bridge is connected to.
pub fn point() -> Option<Point> {
    POINT.lock(|p| *p)
}

pub type Name = heapless::String<16>;

/// `hantek-12ab`: the name on the network, with the end of the MAC address.
pub fn host() -> Name {
    let mac = base_mac_address();
    let mac = mac.as_bytes();
    let mut name = Name::new();
    let _ = core::fmt::write(
        &mut name,
        format_args!("hantek-{:02x}{:02x}", mac[4], mac[5]),
    );
    name
}

pub fn stack(interface: Interface, config: Config) -> (Stack<'static>, Runner<'static, Radio>) {
    static RESOURCES: StaticCell<StackResources<SOCKETS>> = StaticCell::new();
    let rng = Rng::new();
    let seed = u64::from(rng.random()) << 32 | u64::from(rng.random());
    let resources = RESOURCES.init(StackResources::new());
    embassy_net::new(Radio(interface), config, resources, seed)
}

#[embassy_executor::task]
pub async fn run_stack(mut runner: Runner<'static, Radio>) {
    runner.run().await
}

/// An access point of the network.
struct AccessPoint {
    bssid: [u8; 6],
    channel: u8,
    signal: i8,
}

/// The station for `network`, at `point` or at the one that the driver
/// finds the strongest. Its default takes the first one it hears, which may
/// be the farthest.
fn config(network: &Network, point: Option<&AccessPoint>) -> Option<radio::Config> {
    let authentication = if network.password.is_empty() {
        AuthenticationMethodConfig::Open
    } else {
        AuthenticationMethodConfig::Wpa2Personal(network.password.as_str().try_into().ok()?)
    };
    let mut station = StationConfig::default()
        .with_ssid(network.ssid.as_str().try_into().ok()?)
        .with_authentication(authentication)
        .with_scan_method(ScanMethod::AllChannels);
    if let Some(point) = point {
        station = station.with_bssid(point.bssid).with_channel(point.channel);
    }
    Some(radio::Config::Station(station))
}

/// Searches for the access points of `network`, and gives the strongest.
async fn strongest(
    controller: &mut WifiController<'static>,
    network: &Network,
) -> Option<AccessPoint> {
    // The default of 20 ms on a channel misses all but the strong ones.
    let scan = ScanConfig::default()
        .with_ssid(network.ssid.as_str().try_into().ok()?)
        .with_scan_type(ScanTypeConfig::Active {
            min: esp_hal::time::Duration::from_millis(120),
            max: esp_hal::time::Duration::from_millis(200),
        });
    let found = controller
        .scan_async(&scan)
        .await
        .inspect_err(|e| log::warn!("wifi: search: {e:?}"))
        .ok()?;
    let points = found.into_iter().map(|ap| AccessPoint {
        bssid: ap.bssid,
        channel: ap.channel,
        signal: ap.signal_strength,
    });
    points
        .inspect(|p| {
            log::info!(
                "wifi: {:02x?}, channel {}, {} dBm",
                p.bssid,
                p.channel,
                p.signal
            )
        })
        .max_by_key(|p| p.signal)
}

/// Starts the radio as a station of `network`; `connect` is to run then.
pub fn station(
    wifi: WIFI<'static>,
    network: &Network,
) -> Option<(
    WifiController<'static>,
    Stack<'static>,
    Runner<'static, Radio>,
)> {
    let config = ControllerConfig::default().with_initial_config(config(network, None)?);
    let controller = WifiController::new(wifi, config)
        .inspect_err(|e| log::error!("wifi: {e:?}"))
        .ok()?;

    // Without DHCP: `connect` starts it.
    let (stack, runner) = stack(Interface::station(), Config::default());
    Some((controller, stack, runner))
}

fn start_dhcp(stack: Stack<'static>, host: &str) {
    let mut dhcp = DhcpConfig::default();
    dhcp.hostname = host.try_into().ok();
    stack.set_config_v4(ConfigV4::Dhcp(dhcp));
    // That does not wake the stack, and it would send the request only when
    // something else happens. To bind a socket does.
    let (mut rx_meta, mut tx_meta) = ([PacketMetadata::EMPTY; 1], [PacketMetadata::EMPTY; 1]);
    let (mut rx, mut tx) = ([0; 1], [0; 1]);
    let mut socket = UdpSocket::new(stack, &mut rx_meta, &mut rx, &mut tx_meta, &mut tx);
    let _ = socket.bind(WAKE_PORT);
}

/// After so many failures in a row one try is left to the driver: the
/// strongest access point may be the one that refuses.
const DRIVER_CHOOSES: u32 = 3;

/// Keeps the station connected, each time to the access point that is the
/// strongest then.
#[embassy_executor::task]
pub async fn connect(
    mut controller: WifiController<'static>,
    stack: Stack<'static>,
    network: Network,
    host: Name,
) {
    let mut client = tcp::CLIENT.receiver().unwrap();
    let mut failures = 0;
    loop {
        // The one of the last time is let go before the search.
        if let Some(any) = config(&network, None) {
            let _ = controller.set_config(&any);
        }
        limit_power(&mut controller);
        let point = strongest(&mut controller, &network).await;
        if failures % DRIVER_CHOOSES != DRIVER_CHOOSES - 1
            && let Some(point) = &point
            && let Some(pinned) = config(&network, Some(point))
            && let Err(e) = controller.set_config(&pinned)
        {
            log::warn!("wifi: {e:?}");
        }
        match controller.connect_async().await {
            Ok(info) => {
                log::info!(
                    "wifi: connected, {:02x?}, channel {}",
                    info.bssid,
                    info.channel
                );
                let point = Point {
                    bssid: info.bssid,
                    channel: info.channel,
                };
                POINT.lock(|p| *p = Some(point));
                failures = 0;
            }
            Err(e) => {
                failures += 1;
                log::warn!("wifi: {e:?}");
                led::wifi(Wifi::Failed);
                Timer::after(RETRY).await;
                continue;
            }
        }
        Timer::after(SETTLE).await;
        start_dhcp(stack, &host);
        // The radio sleeps between the beacons only while no program is
        // connected: it would answer late.
        loop {
            let power = if client.try_get() == Some(true) {
                PowerSaveMode::None
            } else {
                PowerSaveMode::Minimum
            };
            if let Err(e) = controller.set_power_saving(power) {
                log::warn!("wifi: {e:?}");
            }
            let read_signal = async {
                loop {
                    let dbm = controller.rssi().ok().and_then(|dbm| dbm.try_into().ok());
                    SIGNAL.store(dbm.unwrap_or(0), Ordering::Relaxed);
                    Timer::after(SIGNAL_PERIOD).await;
                }
            };
            let events = select3(
                controller.wait_for_disconnect_async(),
                client.changed(),
                read_signal,
            );
            match events.await {
                Either3::First(info) => {
                    log::warn!("wifi: disconnected, {:?}", info.map(|i| i.reason));
                    break;
                }
                Either3::Second(_) | Either3::Third(()) => {}
            }
        }
        stack.set_config_v4(ConfigV4::None);
        SIGNAL.store(0, Ordering::Relaxed);
        POINT.lock(|p| *p = None);
        led::wifi(Wifi::Connecting);
    }
}

/// Tells when the bridge gets an address and when it loses it.
#[embassy_executor::task]
pub async fn address(stack: Stack<'static>, store: &'static Shared) {
    loop {
        stack.wait_config_up().await;
        if let Some(config) = stack.config_v4() {
            log::info!("wifi: address {}", config.address);
        }
        led::wifi(Wifi::Connected);
        ota::confirm(store).await;
        stack.wait_config_down().await;
        log::warn!("wifi: no address");
        led::wifi(Wifi::Connecting);
    }
}
