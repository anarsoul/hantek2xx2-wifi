//! A WiFi bridge for the USB serial port of a Hantek 2xx2 with
//! hantek2xx2-fw. See `ARCHITECTURE.md`; what is not there yet is in
//! `PLAN.md`.

#![no_std]
#![no_main]

extern crate alloc;

mod flash;
mod led;
mod mdns;
mod mode;
mod net;
mod ota;
mod power;
mod setup;
mod sleep;
mod stack;
mod store;
mod tcp;
mod usb;
mod web;
mod wifi;

use embassy_executor::Spawner;
use embassy_sync::mutex::Mutex;
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::flash::Flash;
use esp_hal::ram;
use esp_hal::timer::timg::TimerGroup;
use static_cell::StaticCell;

use crate::mode::Mode;
use crate::power::Battery;
use crate::store::Store;

// As the macro has it by default, but for the version.
esp_bootloader_esp_idf::esp_app_desc!(
    ota::VERSION,
    env!("CARGO_PKG_NAME"),
    esp_bootloader_esp_idf::BUILD_TIME,
    esp_bootloader_esp_idf::BUILD_DATE,
    esp_bootloader_esp_idf::ESP_IDF_COMPATIBLE_VERSION,
    esp_bootloader_esp_idf::MMU_PAGE_SIZE,
    0,
    u16::MAX,
    esp_bootloader_esp_idf::SECURE_VERSION
);

/// Bytes of the memory that the bootloader used, free after the start.
const RECLAIMED: usize = 64 * 1024;

/// After a panic was printed.
#[unsafe(no_mangle)]
extern "Rust" fn custom_halt() -> ! {
    esp_hal::system::software_reset()
}

#[esp_hal::main]
async fn main(spawner: Spawner) {
    stack::paint();
    // The slowest clock that the radio works with: the board gets hot.
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::_80MHz);
    let mut peripherals = esp_hal::init(config);
    // UART0: the scope has the USB port.
    esp_log::init_uart!(peripherals);
    // For the radio, and the pages of the setup.
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: RECLAIMED);
    esp_alloc::heap_allocator!(size: 72 * 1024);
    esp_rtos::start(TimerGroup::new(peripherals.TIMG0).timer0);

    sleep::release_led(peripherals.GPIO48.reborrow());
    let asked = mode::take();
    if asked == Mode::Sleep {
        log::info!("sleep, until BOOT or RESET");
        sleep::sleep(
            peripherals.LPWR,
            peripherals.GPIO0,
            (peripherals.GPIO19, peripherals.GPIO20),
            peripherals.GPIO48,
            peripherals.RMT,
            peripherals.RMT_CH0,
        )
        .await
    }

    static STORE: StaticCell<store::Shared> = StaticCell::new();
    let flash = Flash::new(peripherals.FLASH, Default::default()).expect("the flash");
    let mut store = Store::new(flash);
    ota::start(&mut store).await;
    // After the start was counted: if this fails, the firmware before comes
    // back.
    flash::start();
    let network = store.network().await;
    let token = store.token().await;
    let store = STORE.init(Mutex::new(store));
    let mut battery = Battery::new(peripherals.ADC1, peripherals.GPIO3);
    let power = battery.read();
    let mode = match asked {
        // Before the radio starts, which takes the most.
        _ if !power.enough(asked == Mode::Low) => Mode::Low,
        Mode::Bridge | Mode::Low if network.is_some() => Mode::Bridge,
        _ => Mode::Setup,
    };
    let host = wifi::host();
    log::info!(
        "{} {}, {host}, {mode:?}, {power:?}",
        env!("CARGO_PKG_NAME"),
        ota::VERSION
    );

    let led = led::run(
        peripherals.RMT,
        peripherals.RMT_CH0,
        peripherals.GPIO48,
        mode,
    );
    spawner.spawn(led.unwrap());
    spawner.spawn(mode::button(peripherals.GPIO0, mode).unwrap());

    spawner.spawn(power::run(battery, mode).unwrap());

    match (mode, network) {
        (Mode::Low | Mode::Sleep, _) => {}
        (Mode::Bridge, Some(network)) => {
            let usb = usb::run(peripherals.USB_FS, peripherals.GPIO20, peripherals.GPIO19);
            spawner.spawn(usb.unwrap());
            let station = wifi::station(peripherals.WIFI, &network);
            let (controller, stack, runner) = station.expect("the radio");
            spawner.spawn(wifi::run_stack(runner).unwrap());
            spawner.spawn(wifi::connect(controller, stack, network.clone(), host.clone()).unwrap());
            spawner.spawn(wifi::address(stack, store).unwrap());
            web::start(spawner, stack, &host, &network.ssid, store, token);
            tcp::start(spawner, stack, &host);
            spawner.spawn(mdns::run(stack, host).unwrap());
        }
        (_, network) => setup::run(spawner, peripherals.WIFI, store, host, network.is_some()).await,
    }
}
