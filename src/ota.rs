//! Updates over the air: an image goes into the slot that does not run, and
//! is on trial until the bridge was reached with it.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use bridge::image::{self, Check};
use bridge::trial::{self, Trial, Verdict};
use embassy_net::tcp::TcpSocket;
use esp_bootloader_esp_idf::ota_updater::OtaUpdater;
use esp_bootloader_esp_idf::partitions::{
    AppPartitionSubType, Error, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionType,
    read_partition_table,
};

use crate::mode::{self, Mode};
use crate::store::{Shared, Store};
use crate::{power, tcp};

pub const VERSION: &str = env!("FIRMWARE_VERSION");

/// The flash is erased and written in pieces of this size.
const SECTOR: usize = 4096;
/// Bytes that are read back at once to compare them.
const COMPARED: usize = 256;

/// An image is being written, or the restart after it is due.
static BUSY: AtomicBool = AtomicBool::new(false);
/// The firmware that runs is not confirmed yet.
static ON_TRIAL: AtomicBool = AtomicBool::new(false);

/// The number of the slot that runs, or `NO_SLOT`.
static SLOT: AtomicU8 = AtomicU8::new(NO_SLOT);
const NO_SLOT: u8 = u8::MAX;

/// The slot that runs, if the flash has slots.
pub fn slot() -> Option<u8> {
    Some(SLOT.load(Ordering::Relaxed)).filter(|&slot| slot != NO_SLOT)
}

pub fn busy() -> bool {
    BUSY.load(Ordering::Relaxed)
}

/// The status line and the text that tell why there is no update.
pub type Refusal = (&'static str, &'static str);

const FLASH_FAILED: Refusal = (
    "500 Internal Server Error",
    "The flash could not be written. The firmware from before stays.",
);

fn number(slot: AppPartitionSubType) -> Option<u8> {
    match slot {
        AppPartitionSubType::Ota0 => Some(0),
        AppPartitionSubType::Ota1 => Some(1),
        _ => None,
    }
}

/// The slot that runs. None on a board that was flashed without
/// `partitions.csv`.
fn booted(flash: &mut FlashStorage<'static>) -> Option<u8> {
    let mut table = [0; PARTITION_TABLE_MAX_LEN];
    let table = read_partition_table(flash, &mut table).ok()?;
    match table.booted_partition().ok()??.partition_type() {
        PartitionType::App(slot) => number(slot),
        _ => None,
    }
}

/// Selects the slot that does not run for the next start.
fn switch(flash: &mut FlashStorage<'static>) -> Result<(), Error> {
    let mut table = [0; PARTITION_TABLE_MAX_LEN];
    OtaUpdater::new(flash, &mut table)?.activate_next_partition()
}

/// Counts this start of a firmware on trial, and goes back to the one before
/// if it was never confirmed. To be called before anything that may fail.
pub async fn start(store: &mut Store) {
    let slot = booted(store.flash());
    SLOT.store(slot.unwrap_or(NO_SLOT), Ordering::Relaxed);
    log::info!("ota: {VERSION}, slot {slot:?}");
    let saved = store.trial().await;
    match trial::start(saved, slot) {
        Verdict::Settled => {}
        Verdict::Over => {
            log::warn!("ota: the new firmware does not run");
            store.save_trial(None).await;
        }
        Verdict::Goes(trial) => {
            log::warn!("ota: on trial, start {}", trial.starts);
            store.save_trial(Some(trial)).await;
            ON_TRIAL.store(true, Ordering::Relaxed);
        }
        Verdict::Failed => {
            log::error!("ota: never confirmed, back to the firmware before");
            if let Err(e) = switch(store.flash()) {
                log::error!("ota: {e:?}");
            }
            store.save_trial(None).await;
            // By the task of the button: not while BOOT is down.
            mode::request(Mode::Bridge);
        }
    }
}

/// The bridge was reached, so this firmware stays.
pub async fn confirm(store: &Shared) {
    if ON_TRIAL.swap(false, Ordering::Relaxed) {
        store.lock().await.save_trial(None).await;
        log::info!("ota: {VERSION} is confirmed");
    }
}

/// `BUSY` while this is there.
struct Busy;

impl Busy {
    fn new() -> Self {
        BUSY.store(true, Ordering::Relaxed);
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Relaxed);
    }
}

/// Fills `sector` up to `length` bytes, from `first` and then from the socket.
async fn fill(
    sector: &mut Vec<u8>,
    length: usize,
    first: &mut &[u8],
    socket: &mut TcpSocket<'_>,
) -> Result<(), Refusal> {
    sector.clear();
    let (now, later) = first.split_at(first.len().min(length));
    sector.extend_from_slice(now);
    *first = later;
    let mut n = now.len();
    sector.resize(length, 0);
    while n < length {
        match socket.read(&mut sector[n..]).await {
            Ok(0) | Err(_) => return Err(("400 Bad Request", "The image did not arrive whole.")),
            Ok(read) => n += read,
        }
    }
    Ok(())
}

/// Writes one sector of the slot that does not run, and compares it.
fn write(updater: &mut OtaUpdater<'_, 'static>, at: usize, bytes: &[u8]) -> Result<bool, Error> {
    let (mut slot, _) = updater.next_partition()?;
    let at = at as u32;
    slot.erase(at, at + SECTOR as u32)?;
    slot.write(at, bytes)?;
    let mut read = [0; COMPARED];
    for (i, piece) in bytes.chunks(COMPARED).enumerate() {
        let read = &mut read[..piece.len()];
        slot.read(at + (i * COMPARED) as u32, read)?;
        if read != piece {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Takes an image of `length` bytes, of which `first` is there already, and
/// selects it for the next start. Gives its version; the board is to be
/// restarted then, and `busy` stays true until that.
pub async fn install(
    store: &Shared,
    mut first: &[u8],
    length: usize,
    socket: &mut TcpSocket<'_>,
) -> Result<heapless::String<32>, Refusal> {
    // A low battery would restart the board without the radio, and the new
    // firmware could not show that it works.
    if !power::power().enough(true) {
        return Err(("409 Conflict", "The battery is too low for an update."));
    }
    let Ok(_turn) = tcp::TURN.try_lock() else {
        return Err(("409 Conflict", "A program uses the scope. Close it first."));
    };
    let Ok(mut store) = store.try_lock() else {
        return Err(("409 Conflict", "Another update is running."));
    };
    let busy = Busy::new();

    let mut check =
        Check::new(length).ok_or(("400 Bad Request", image::Wrong::NotAnImage.text()))?;
    // Not on the stack or in the task: they are seldom needed.
    let (mut table, mut sector) = (Vec::new(), Vec::new());
    if table.try_reserve_exact(PARTITION_TABLE_MAX_LEN).is_err()
        || sector.try_reserve_exact(SECTOR).is_err()
    {
        return Err(("503 Service Unavailable", "There is no memory left."));
    }
    table.resize(PARTITION_TABLE_MAX_LEN, 0);
    let table: &mut [u8; PARTITION_TABLE_MAX_LEN] =
        table.as_mut_slice().try_into().expect("its length");
    let mut updater = OtaUpdater::new(store.flash(), table).map_err(|e| {
        log::error!("ota: {e:?}");
        let text = "There are no slots for updates: flash the board over USB once.";
        ("500 Internal Server Error", text)
    })?;
    let (room, slot) = {
        let (region, slot) = updater.next_partition().map_err(|_| FLASH_FAILED)?;
        (region.capacity(), number(slot).ok_or(FLASH_FAILED)?)
    };
    if length > room {
        return Err(("413 Content Too Large", "The image is too large."));
    }

    let mut version = heapless::String::new();
    let mut at = 0;
    while at < length {
        let n = SECTOR.min(length - at);
        fill(&mut sector, n, &mut first, socket).await?;
        if at == 0 {
            version = image::check(&sector, env!("CARGO_PKG_NAME"))
                .map_err(|wrong| ("400 Bad Request", wrong.text()))?;
            log::info!("ota: {version}, {length} bytes, into slot {slot}");
        }
        check.update(&sector);
        // The flash takes whole words.
        sector.resize(n.next_multiple_of(4), 0xff);
        match write(&mut updater, at, &sector) {
            Ok(true) => {}
            result => {
                log::error!("ota: at {at:#x}: {result:?}");
                return Err(FLASH_FAILED);
            }
        }
        at += n;
    }
    if !check.whole() {
        return Err(("400 Bad Request", "The image is damaged."));
    }
    // The trial first: if the power goes in between, the old firmware starts
    // and ends it.
    if !store.save_trial(Some(Trial::new(slot))).await {
        return Err(FLASH_FAILED);
    }
    if let Err(e) = switch(store.flash()) {
        log::error!("ota: {e:?}");
        store.save_trial(None).await;
        return Err(FLASH_FAILED);
    }
    log::info!("ota: {version} starts next");
    core::mem::forget(busy);
    Ok(version)
}
