//! How the flash is read: with four lines (QIO) in place of the two (DIO)
//! that the bootloader of espflash sets, and at the clock below. Done here
//! and not in the bootloader, so that an update over the air brings it.
//!
//! The steps are those of `bootloader_enable_qio_mode` of ESP-IDF, but the
//! bit QE of the chip is set until the power goes only (command 50h), so
//! nothing in the chip changes for good.

use alloc::format;
use alloc::string::String;
use core::sync::atomic::{AtomicU32, Ordering};

use embassy_sync::blocking_mutex::CriticalSectionMutex;
use esp_hal::ram;

/// The divider of the 80 MHz of the flash controller.
const DIVIDER: u8 = 2;

/// The controller of the caches, and the one for commands.
const SPI0: usize = 0x6000_3000;
const SPI1: usize = 0x6000_2000;
const CMD: usize = 0x00;
const CTRL: usize = 0x08;
const CLOCK: usize = 0x14;
const USER: usize = 0x18;
const USER1: usize = 0x1c;
const USER2: usize = 0x20;
const MOSI_DLEN: usize = 0x24;
const MISO_DLEN: usize = 0x28;
const W0: usize = 0x58;

const CMD_USR: u32 = 1 << 18;
const CTRL_WP: u32 = 1 << 21;
const CTRL_QIO: u32 = 1 << 24;
const CTRL_DIO: u32 = 1 << 23;
const USER_COMMAND: u32 = 1 << 31;
const USER_MISO: u32 = 1 << 28;
const USER_MOSI: u32 = 1 << 27;
const CLOCK_UNDIVIDED: u32 = 1 << 31;

/// The commands of the chip.
const READ_STATUS_2: u32 = 0x35;
const WRITE_STATUS_2: u32 = 0x31;
const ENABLE_VOLATILE: u32 = 0x50;
/// The bit QE in the second status register.
const QE: u32 = 1 << 1;

/// The modes of the ROM.
const QIO: u32 = 0;
const DIO: u32 = 2;

/// Words from the start of the flash that are read before and after.
const SAMPLE: usize = 64;

/// The second status register, before and after.
static STATUS: AtomicU32 = AtomicU32::new(0);

#[repr(C)]
struct Chip {
    device_id: u32,
}

unsafe extern "C" {
    static rom_spiflash_legacy_data: *const Chip;
    fn esp_rom_spiflash_wait_idle(chip: *const Chip) -> i32;
    fn esp_rom_spiflash_read(from: u32, to: *mut u32, len: i32) -> i32;
    fn esp_rom_spiflash_config_readmode(mode: u32) -> i32;
    fn esp_rom_spiflash_config_clk(divider: u8, spi: u8) -> i32;
    fn esp_rom_spiflash_select_qio_pins(wp: u8, pins: u32);
    fn esp_rom_efuse_get_flash_wp_gpio() -> u8;
    fn esp_rom_efuse_get_flash_gpio_info() -> u32;
    fn Cache_Suspend_ICache() -> u32;
    fn Cache_Resume_ICache(autoload: u32);
    fn Cache_Suspend_DCache() -> u32;
    fn Cache_Resume_DCache(autoload: u32);
}

#[inline(always)]
unsafe fn get(at: usize) -> u32 {
    unsafe { (at as *const u32).read_volatile() }
}

#[inline(always)]
unsafe fn set(at: usize, value: u32) {
    unsafe { (at as *mut u32).write_volatile(value) }
}

/// Sends a command, with a byte after it (`output`) or one back (`input`).
#[ram]
unsafe fn command(command: u32, output: Option<u32>, input: bool) -> u32 {
    unsafe {
        let old = (
            get(SPI1 + CTRL),
            get(SPI1 + USER),
            get(SPI1 + USER1),
            get(SPI1 + USER2),
        );
        set(SPI1 + CTRL, CTRL_WP);
        let mut user = USER_COMMAND;
        if let Some(byte) = output {
            user |= USER_MOSI;
            set(SPI1 + MOSI_DLEN, 7);
            set(SPI1 + W0, byte);
        }
        if input {
            user |= USER_MISO;
            set(SPI1 + MISO_DLEN, 7);
        }
        set(SPI1 + USER, user);
        set(SPI1 + USER2, 7 << 28 | command);
        set(SPI1 + CMD, CMD_USR);
        while get(SPI1 + CMD) & CMD_USR != 0 {}
        set(SPI1 + CTRL, old.0);
        set(SPI1 + USER, old.1);
        set(SPI1 + USER1, old.2);
        set(SPI1 + USER2, old.3);
        get(SPI1 + W0) & 0xff
    }
}

/// With the caches suspended: nothing here may be in the flash.
#[ram]
unsafe fn switch(chip: *const Chip) -> u32 {
    unsafe {
        let (mut before, mut after) = ([0u32; SAMPLE], [0u32; SAMPLE]);
        let len = (SAMPLE * 4) as i32;
        let icache = Cache_Suspend_ICache();
        let dcache = Cache_Suspend_DCache();
        esp_rom_spiflash_wait_idle(chip);
        let mut good = esp_rom_spiflash_read(0, before.as_mut_ptr(), len) == 0;

        let old = command(READ_STATUS_2, None, true);
        if old & QE == 0 {
            command(ENABLE_VOLATILE, None, false);
            command(WRITE_STATUS_2, Some(old | QE), false);
            esp_rom_spiflash_wait_idle(chip);
        }
        let new = command(READ_STATUS_2, None, true);

        // 0xff: nothing answers.
        if good && new & QE != 0 && new != 0xff {
            esp_rom_spiflash_config_readmode(QIO);
            esp_rom_spiflash_select_qio_pins(
                esp_rom_efuse_get_flash_wp_gpio(),
                esp_rom_efuse_get_flash_gpio_info(),
            );
            esp_rom_spiflash_config_clk(DIVIDER, 0);
            esp_rom_spiflash_config_clk(DIVIDER, 1);
            good = esp_rom_spiflash_read(0, after.as_mut_ptr(), len) == 0;
            let (a, b) = (before.as_ptr(), after.as_ptr());
            let mut n = 0;
            while n < SAMPLE {
                good &= a.add(n).read_volatile() == b.add(n).read_volatile();
                n += 1;
            }
            if !good {
                esp_rom_spiflash_config_readmode(DIO);
            }
        }
        Cache_Resume_DCache(dcache);
        Cache_Resume_ICache(icache);
        old << 8 | new
    }
}

/// Sets the mode and the clock. A chip that does not take QE, or that reads
/// something else then, stays in DIO. The second core must not run.
pub fn start() {
    // Safety: nothing else uses the flash, and no interrupt comes between.
    let status = unsafe {
        let chip = rom_spiflash_legacy_data;
        CriticalSectionMutex::new(()).lock(|_| switch(chip))
    };
    STATUS.store(status, Ordering::Relaxed);
}

/// The mode, the clock in MHz, the ID of the chip and its second status
/// register before and after, as the controller of the caches has them now.
pub fn text() -> String {
    // Safety: only reads.
    let (ctrl, clock, id) = unsafe {
        let id = (*rom_spiflash_legacy_data).device_id;
        (get(SPI0 + CTRL), get(SPI0 + CLOCK), id)
    };
    let mode = match ctrl {
        c if c & CTRL_QIO != 0 => "QIO",
        c if c & CTRL_DIO != 0 => "DIO",
        _ => "other",
    };
    let divider = match clock {
        c if c & CLOCK_UNDIVIDED != 0 => 1,
        c => (c >> 16 & 0xff) + 1,
    };
    let status = STATUS.load(Ordering::Relaxed);
    format!("{mode} {} MHz, {id:06x}, {status:04x}", 80 / divider)
}
