//! The battery: measures it, and has the board restart without the radio
//! when it is low, or into deep sleep when nobody needs it.

use core::sync::atomic::{AtomicU8, AtomicU16, Ordering};

use bridge::battery::{Monitor, Power};
use bridge::idle::Idle;
use embassy_time::{Duration, Instant, Ticker};
use esp_hal::Blocking;
use esp_hal::analog::adc::{Adc, AdcCalCurve, AdcConfig, AdcPin, Attenuation};
use esp_hal::peripherals::{ADC1, GPIO3};

use crate::mode::{self, Mode};
use crate::{ota, setup, usb};

const PERIOD: Duration = Duration::from_secs(1);
/// How long nobody has to need the board before it sleeps.
const PATIENCE: Duration = Duration::from_secs(60);
/// The same in the setup, where somebody may be typing a password.
const SETUP_PATIENCE: Duration = Duration::from_secs(5 * 60);
/// Conversions for one value.
const SAMPLES: u32 = 32;

/// A new value counts for this part: single ones are off by 0.06 V.
const WEIGHT: i32 = 8;

/// The voltage at the input in mV, smoothed.
static INPUT: AtomicU16 = AtomicU16::new(0);

/// The segments of the battery icon, or `NO_LEVEL`.
static LEVEL: AtomicU8 = AtomicU8::new(NO_LEVEL);
const NO_LEVEL: u8 = u8::MAX;

/// The power as it was measured last.
pub fn power() -> Power {
    Power::from_input(input())
}

/// The voltage at the input in mV.
pub fn input() -> u16 {
    INPUT.load(Ordering::Relaxed)
}

/// The filled segments of the battery icon, if it runs from the battery.
pub fn level() -> Option<u8> {
    Some(LEVEL.load(Ordering::Relaxed)).filter(|&level| level != NO_LEVEL)
}

/// GPIO3 is on the board behind a divider of the supply.
pub struct Battery {
    adc: Adc<'static, ADC1<'static>, Blocking>,
    /// The smoothed voltage in 1/16 mV.
    smooth: Option<i32>,
    pin: AdcPin<GPIO3<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
}

impl Battery {
    pub fn new(adc: ADC1<'static>, pin: GPIO3<'static>) -> Self {
        let mut config = AdcConfig::new();
        let pin = config
            .enable_pin_with_cal(pin, Attenuation::_11dB)
            .expect("the calibration of the ADC");
        Battery {
            adc: Adc::new(adc, config).expect("the ADC"),
            smooth: None,
            pin,
        }
    }

    pub fn read(&mut self) -> Power {
        let sum: u32 = (0..SAMPLES)
            .map(|_| u32::from(self.adc.read_blocking(&mut self.pin).unwrap_or(0)))
            .sum();
        let new = (sum * 16 / SAMPLES) as i32;
        let old = self.smooth.unwrap_or(new);
        let smooth = old + (new - old) / WEIGHT;
        self.smooth = Some(smooth);
        INPUT.store((smooth / 16) as u16, Ordering::Relaxed);
        let power = power();
        LEVEL.store(power.level(level()).unwrap_or(NO_LEVEL), Ordering::Relaxed);
        power
    }
}

/// Whether nobody needs the board now.
fn unused(mode: Mode) -> bool {
    match mode {
        Mode::Bridge => usb::SCOPE.try_get() != Some(true) && !ota::busy(),
        // A client sends something every now and then. With a network from
        // before, the setup goes back to the bridge by itself, and sooner.
        Mode::Setup => setup::silent() >= 2,
        // The USB port is off, so whether there is a scope is not known.
        Mode::Low | Mode::Sleep => true,
    }
}

/// Restarts the board without the radio when the battery is low, as a
/// bridge once it is good again, and into deep sleep when it runs from the
/// battery and nobody needed it for long.
#[embassy_executor::task]
pub async fn run(mut battery: Battery, mode: Mode) {
    let mut monitor = Monitor::new(mode == Mode::Low);
    let patience = match mode {
        Mode::Setup => SETUP_PATIENCE,
        _ => PATIENCE,
    };
    let mut idle = Idle::new(patience.as_millis());
    let mut ticker = Ticker::every(PERIOD);
    loop {
        ticker.next().await;
        let power = battery.read();
        let now = Instant::now().as_millis();
        let low = monitor.update(power, now);
        let sleep = idle.update(matches!(power, Power::Battery(_)) && unused(mode), now);
        if low != (mode == Mode::Low) {
            log::warn!("power: {power:?}");
            mode::request(if low { Mode::Low } else { Mode::Bridge });
        } else if sleep {
            mode::request(Mode::Sleep);
        }
    }
}
