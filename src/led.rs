//! The LED of the board: a WS2812 on GPIO48, driven by the RMT. A plain red
//! LED hangs on the same pin and flickers with the data.

use bridge::status::{Colour, Status, Wifi};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Duration, Instant, Ticker, Timer};
use esp_hal::Async;
use esp_hal::gpio::{Level, Output};
use esp_hal::peripherals::{GPIO48, RMT, RMT_CH0};
use esp_hal::rmt::{PulseCode, Rmt, RmtConfig, TxChannel, TxConfig};
use esp_hal::time::Rate;

use crate::mode::Mode;
use crate::{tcp, usb};

/// How often the LED may change.
const PERIOD: Duration = Duration::from_millis(50);

/// The RMT counts in 50 ns.
const TICKS: Rate = Rate::from_mhz(20);
/// 0.4 us high and 0.85 us low.
const ZERO: PulseCode = PulseCode::new(Level::High, 8, Level::Low, 17);
/// 0.8 us high and 0.45 us low.
const ONE: PulseCode = PulseCode::new(Level::High, 16, Level::Low, 9);

static WIFI: Mutex<CriticalSectionRawMutex, Wifi> = Mutex::new(Wifi::Connecting);

/// Tells how it is with the WiFi from now on.
pub fn wifi(wifi: Wifi) {
    WIFI.lock(|w| *w = wifi);
}

/// How long the LED flickers after bytes went through.
const TRAFFIC_MS: u32 = 300;

fn status(mode: Mode) -> Status {
    match mode {
        Mode::Setup => Status::Setup,
        Mode::Low => Status::LowBattery,
        Mode::Sleep => Status::Asleep,
        Mode::Bridge => Status::bridge(
            WIFI.lock(|w| *w),
            usb::SCOPE.try_get() == Some(true),
            tcp::traffic(TRAFFIC_MS),
        ),
    }
}

async fn send(channel: &mut TxChannel<'_, Async>, colour: Colour) {
    // Green first, and the highest bit first.
    let bits = u32::from_be_bytes([0, colour.green, colour.red, colour.blue]);
    let codes: [PulseCode; 24] =
        core::array::from_fn(|i| if bits >> (23 - i) & 1 == 1 { ONE } else { ZERO });
    if let Err(e) = channel.transmit_async(&codes).await {
        log::warn!("led: {e:?}");
    }
}

/// How long the line has to be low for the LED to take the colour, and to
/// take what follows for a new one.
const LATCH: Duration = Duration::from_millis(1);

/// Turns the LED off for the sleep. The pin has to be low already: esp-hal
/// lets go of a pin that is not a driver yet, it goes up for a moment, and the
/// LED takes that for a first bit. All the others then move by one, and "off"
/// becomes a bright green.
pub async fn off(rmt: RMT<'_>, channel: RMT_CH0<'_>, pin: Output<'_>) {
    let rmt = Rmt::new(rmt, RmtConfig::default()).unwrap().into_async();
    let config = TxConfig::default().with_tick_rate(TICKS);
    let mut channel = rmt.async_tx_channel(channel, config).unwrap().with_pin(pin);
    // Twice: nothing corrects it during the sleep.
    for _ in 0..2 {
        Timer::after(LATCH).await;
        send(&mut channel, Status::Asleep.colour(0)).await;
    }
    Timer::after(LATCH).await;
}

#[embassy_executor::task]
pub async fn run(rmt: RMT<'static>, channel: RMT_CH0<'static>, pin: GPIO48<'static>, mode: Mode) {
    let rmt = Rmt::new(rmt, RmtConfig::default()).unwrap().into_async();
    let config = TxConfig::default().with_tick_rate(TICKS);
    let mut channel = rmt.async_tx_channel(channel, config).unwrap().with_pin(pin);

    let mut ticker = Ticker::every(PERIOD);
    let mut shown = None;
    loop {
        let colour = status(mode).colour(Instant::now().as_millis());
        if shown != Some(colour) {
            send(&mut channel, colour).await;
            shown = Some(colour);
        }
        ticker.next().await;
    }
}
