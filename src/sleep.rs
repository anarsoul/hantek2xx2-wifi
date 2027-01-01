//! Deep sleep, for the battery to last while nobody uses the bridge. Only
//! BOOT and RESET end it, and both start the board anew.

use embassy_time::{Duration, Timer};
use esp_hal::gpio::{
    Event, Flex, Input, InputConfig, Level, Output, OutputConfig, Pull, WakeupConfig,
};
use esp_hal::peripherals::{GPIO0, GPIO19, GPIO20, GPIO48, LPWR, RMT, RMT_CH0};
use esp_hal::rtc_cntl::sleep::{LowPower, RtcSleepConfig};

use crate::led;

/// `RTC_CNTL_DBG_ATTEN_DEEPSLEEP_DEFAULT` of ESP-IDF for the ESP32-S3.
const ATTENUATION: u8 = 14;

/// Takes back the hold of the LED from the sleep before: it outlasts the
/// wake, and the LED would stay dark.
pub fn release_led(led: GPIO48<'_>) {
    LPWR::regs().dig_iso().modify(|_, w| {
        w.dg_pad_autohold_en().clear_bit();
        w.clr_dg_pad_autohold().set_bit()
    });
    Output::new(led, Level::Low, OutputConfig::default()).set_pad_hold(false);
}

/// Sleeps. To be called right after a start, before the radio and the USB
/// host run, and with BOOT up.
pub async fn sleep(
    lpwr: LPWR<'static>,
    boot: GPIO0<'static>,
    usb: (GPIO19<'static>, GPIO20<'static>),
    led: GPIO48<'static>,
    rmt: RMT<'static>,
    channel: RMT_CH0<'static>,
) -> ! {
    // One setup of the pin for all of this: each one lets go of it for a
    // moment, which the WS2812 may take for a bit.
    let mut led = Flex::new(led);
    led.set_low();
    led.set_output_enable(true);
    // SAFETY: `held` only holds the pad, after `led::off` is done with the
    // output.
    let (mut held, output) = unsafe { led.split_into_drivers() };
    // The LED keeps its colour until it is told another.
    led::off(rmt, channel, output).await;
    // The plain red LED on the same pin is lit while the pin is high, and
    // dimly while it is let go. The RMT left it low.
    held.set_pad_hold(true);
    // The hold of a pin like this one works in deep sleep only with this
    // (`gpio_deep_sleep_hold_en` of ESP-IDF); esp-hal does not set it.
    LPWR::regs()
        .dig_iso()
        .modify(|_, w| w.dg_pad_autohold_en().set_bit());

    // After a start the serial port of the chip has these pins, with a
    // pull-up on D+.
    let floating = InputConfig::default().with_pull(Pull::None);
    let _usb = (Input::new(usb.0, floating), Input::new(usb.1, floating));

    let mut boot = Input::new(boot, InputConfig::default().with_pull(Pull::Up));
    boot.apply_wakeup_config(&WakeupConfig::default().with_low_power_path(true))
        .expect("GPIO0 can end the sleep");
    // For the pull-up, and for the log to get out of the UART.
    Timer::after(Duration::from_millis(20)).await;
    boot.listen(Event::LowLevel);

    // `deep` turns the RTC regulator off, and without it ESP-IDF does not
    // support RTC pins as inputs, so BOOT might not work. These two are what
    // ESP-IDF uses by default.
    let mut config = RtcSleepConfig::deep();
    config.set_rtc_regulator_fpu(true);
    config.set_dbg_atten_slp(ATTENUATION);
    LowPower::new(lpwr).sleep_deep(config)
}
