//! What the board does after this start, bridge or setup, and the BOOT
//! button, which switches to the other one with a restart.

use core::sync::atomic::{AtomicU32, Ordering};

use embassy_time::{Duration, Timer};
use esp_hal::gpio::{Input, InputConfig, Pull};
use esp_hal::peripherals::GPIO0;
use esp_hal::ram;
use esp_hal::system::software_reset;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Bridge,
    Setup,
}

/// `REQUEST` with this asks for the setup after the restart. After power-on
/// the memory holds anything, so it is not a number likely to be there.
const SETUP: u32 = 0x5e7b_0a9d;

/// Keeps its value over `software_reset`.
#[ram(unstable(rtc_fast, persistent))]
static mut REQUEST: u32 = 0;

fn request() -> &'static AtomicU32 {
    // SAFETY: nothing else uses `REQUEST`, and an `AtomicU32` has the size
    // and the alignment of a `u32`.
    unsafe { AtomicU32::from_ptr(&raw mut REQUEST) }
}

/// The mode for this start. The request for the setup counts once: the start
/// after this one is a bridge again.
pub fn take() -> Mode {
    if request().swap(0, Ordering::Relaxed) == SETUP {
        Mode::Setup
    } else {
        Mode::Bridge
    }
}

/// Restarts the board in `mode`.
pub fn restart(mode: Mode) -> ! {
    let value = match mode {
        Mode::Bridge => 0,
        Mode::Setup => SETUP,
    };
    request().store(value, Ordering::Relaxed);
    software_reset()
}

/// How long the level has to stay for a press or a release.
const DEBOUNCE: Duration = Duration::from_millis(50);

#[embassy_executor::task]
pub async fn button(pin: GPIO0<'static>, mode: Mode) {
    let mut button = Input::new(pin, InputConfig::default().with_pull(Pull::Up));
    // The button may still be held from the start.
    button.wait_for_high().await;
    loop {
        button.wait_for_low().await;
        Timer::after(DEBOUNCE).await;
        if button.is_low() {
            break;
        }
    }
    // GPIO0 low at a reset starts the bootloader of the ROM: only once the
    // button is up.
    loop {
        button.wait_for_high().await;
        Timer::after(DEBOUNCE).await;
        if button.is_high() {
            break;
        }
    }
    let next = match mode {
        Mode::Bridge => Mode::Setup,
        Mode::Setup => Mode::Bridge,
    };
    log::info!("button: restart, {next:?}");
    // For the line to get out of the UART.
    Timer::after(Duration::from_millis(20)).await;
    restart(next)
}
