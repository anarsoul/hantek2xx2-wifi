//! What the board does after this start, and the BOOT button, which switches
//! between bridge and setup with a restart.

use core::sync::atomic::{AtomicU32, Ordering};

use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use esp_hal::gpio::{Input, InputConfig, Pull};
use esp_hal::peripherals::GPIO0;
use esp_hal::ram;
use esp_hal::system::software_reset;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Bridge,
    Setup,
    /// The battery is low: no radio and no USB.
    Low,
    /// Deep sleep, until BOOT or RESET is pressed.
    Sleep,
}

/// `REQUEST` with one of these asks for the setup or for the sleep
/// after the restart, or tells that the battery was low. After power-on the memory holds anything,
/// so they are not numbers likely to be there.
const SETUP: u32 = 0x5e7b_0a9d;
const LOW: u32 = 0xba77_10f3;
const SLEEP: u32 = 0x51ee_9c26;

/// Keeps its value over `software_reset`.
#[ram(unstable(rtc_fast, persistent))]
static mut REQUEST: u32 = 0;

fn request_word() -> &'static AtomicU32 {
    // SAFETY: nothing else uses `REQUEST`, and an `AtomicU32` has the size
    // and the alignment of a `u32`.
    unsafe { AtomicU32::from_ptr(&raw mut REQUEST) }
}

/// The mode for this start. A request counts once: the start after this one
/// is a bridge again.
pub fn take() -> Mode {
    match request_word().swap(0, Ordering::Relaxed) {
        SETUP => Mode::Setup,
        LOW => Mode::Low,
        SLEEP => Mode::Sleep,
        _ => Mode::Bridge,
    }
}

static RESTART: Signal<CriticalSectionRawMutex, Mode> = Signal::new();

/// Has the board restart in `mode`, once BOOT is up.
pub fn request(mode: Mode) {
    RESTART.signal(mode);
}

/// How long the level has to stay for a press or a release.
const DEBOUNCE: Duration = Duration::from_millis(50);

/// Until BOOT is pressed.
async fn pressed(button: &mut Input<'_>) {
    loop {
        button.wait_for_low().await;
        Timer::after(DEBOUNCE).await;
        if button.is_low() {
            return;
        }
    }
}

/// Restarts the board when BOOT is pressed or `request` asks for it.
#[embassy_executor::task]
pub async fn button(pin: GPIO0<'static>, mode: Mode) {
    let mut button = Input::new(pin, InputConfig::default().with_pull(Pull::Up));
    // The button may still be held from the start.
    button.wait_for_high().await;
    let next = match select(RESTART.wait(), pressed(&mut button)).await {
        Either::First(next) => next,
        Either::Second(()) => match mode {
            Mode::Bridge => Mode::Setup,
            // With a low battery: another try.
            Mode::Setup | Mode::Low | Mode::Sleep => Mode::Bridge,
        },
    };
    // GPIO0 low at a reset starts the bootloader of the ROM: only once the
    // button is up.
    loop {
        button.wait_for_high().await;
        Timer::after(DEBOUNCE).await;
        if button.is_high() {
            break;
        }
    }
    log::info!("restart, {next:?}");
    let word = match next {
        Mode::Bridge => 0,
        Mode::Setup => SETUP,
        Mode::Low => LOW,
        Mode::Sleep => SLEEP,
    };
    request_word().store(word, Ordering::Relaxed);
    // For the line to get out of the UART.
    Timer::after(Duration::from_millis(20)).await;
    software_reset()
}
