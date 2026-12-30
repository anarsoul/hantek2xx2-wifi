//! The WiFi as a station, and what both modes need for the network.

use bridge::network::Network;
use bridge::status::Wifi;
use embassy_futures::select::{Either, select};
use embassy_net::{Config, DhcpConfig, Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use esp_hal::efuse::base_mac_address;
use esp_hal::peripherals::WIFI;
use esp_hal::rng::Rng;
use esp_radio::wifi::sta::StationConfig;
use esp_radio::wifi::{
    self as radio, AuthenticationMethodConfig, ControllerConfig, Interface, PowerSaveMode,
    WifiController,
};
use static_cell::StaticCell;

use crate::net::Radio;
use crate::{led, tcp};

/// Two programs, mDNS, DHCP and one to spare; for the setup three of HTTP,
/// DHCP and DNS.
pub const SOCKETS: usize = 6;
/// The time between two tries to connect.
const RETRY: Duration = Duration::from_secs(3);

/// The power of the transmitter in 0.25 dBm: 2 dBm, the least there is.
/// The SuperMini was not heard at 8.5 dBm and more, see `PLAN.md`.
const POWER: i8 = 8;

/// To be called once the radio runs.
pub fn limit_power(controller: &mut WifiController<'static>) {
    if let Err(e) = controller.set_max_tx_power(POWER) {
        log::error!("wifi: power: {e:?}");
    }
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

/// Starts the radio as a station of `network`; `connect` is to run then.
pub fn station(
    wifi: WIFI<'static>,
    network: &Network,
    host: &str,
) -> Option<(
    WifiController<'static>,
    Stack<'static>,
    Runner<'static, Radio>,
)> {
    let authentication = if network.password.is_empty() {
        AuthenticationMethodConfig::Open
    } else {
        AuthenticationMethodConfig::Wpa2Personal(network.password.as_str().try_into().ok()?)
    };
    let station = StationConfig::default()
        .with_ssid(network.ssid.as_str().try_into().ok()?)
        .with_authentication(authentication);
    let config = ControllerConfig::default().with_initial_config(radio::Config::Station(station));
    let mut controller = WifiController::new(wifi, config)
        .inspect_err(|e| log::error!("wifi: {e:?}"))
        .ok()?;
    limit_power(&mut controller);

    let mut dhcp = DhcpConfig::default();
    dhcp.hostname = host.try_into().ok();
    let (stack, runner) = stack(Interface::station(), Config::dhcpv4(dhcp));
    Some((controller, stack, runner))
}

/// Keeps the station connected.
#[embassy_executor::task]
pub async fn connect(mut controller: WifiController<'static>) {
    let mut client = tcp::CLIENT.receiver().unwrap();
    loop {
        match controller.connect_async().await {
            Ok(info) => log::info!("wifi: connected, channel {}", info.channel),
            Err(e) => {
                log::warn!("wifi: {e:?}");
                led::wifi(Wifi::Failed);
                Timer::after(RETRY).await;
                continue;
            }
        }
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
            match select(controller.wait_for_disconnect_async(), client.changed()).await {
                Either::First(info) => {
                    log::warn!("wifi: disconnected, {:?}", info.map(|i| i.reason));
                    break;
                }
                Either::Second(_) => {}
            }
        }
        led::wifi(Wifi::Connecting);
    }
}

/// Tells when the bridge gets an address and when it loses it.
#[embassy_executor::task]
pub async fn address(stack: Stack<'static>) {
    loop {
        stack.wait_config_up().await;
        if let Some(config) = stack.config_v4() {
            log::info!("wifi: address {}", config.address);
        }
        led::wifi(Wifi::Connected);
        stack.wait_config_down().await;
        log::warn!("wifi: no address");
        led::wifi(Wifi::Connecting);
    }
}
