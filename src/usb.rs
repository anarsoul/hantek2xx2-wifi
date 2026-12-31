//! The scope at the USB port: finds it, and carries bytes between its serial
//! port (CDC ACM) and the pipes below.
//!
//! The class driver of embassy-usb has one `&mut self` for reading and
//! writing, and a read that is given up for a write can lose the packets it
//! already took. So only its search for the interfaces is used, and each
//! endpoint has a pipe of its own here.

use bridge::descriptor::{self, LONGEST, MANUFACTURER};
use embassy_futures::select::{Either, Either3, select, select3};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::pipe::Pipe;
use embassy_sync::signal::Signal;
use embassy_sync::watch::Watch;
use embassy_time::{Duration, Timer, with_timeout};
use embassy_usb::class::cdc_acm::host::{CdcAcmInfo, find_cdc_acm};
use embassy_usb::host::control::SetupPacket;
use embassy_usb::host::{BusHandle, BusRoute, BusState, EnumerationError, bus};
use embassy_usb_driver::host::{HostError, PipeError, UsbHostAllocator, UsbPipe, pipe};
use embassy_usb_driver::{
    Direction, EndpointAddress, EndpointInfo, EndpointInterval, EndpointType, Speed,
};
use esp_hal::peripherals::{GPIO19, GPIO20, USB_FS};
use esp_hal::usb::otg::{Usb, embassy_usb_host::Driver};

/// What a program sends to the scope.
pub static TO_SCOPE: Pipe<CriticalSectionRawMutex, 512> = Pipe::new();
/// What the scope answers. While it is full the scope waits.
pub static FROM_SCOPE: Pipe<CriticalSectionRawMutex, 8192> = Pipe::new();
/// Whether there is a scope that can be opened.
pub static SCOPE: Watch<CriticalSectionRawMutex, bool, 4> = Watch::new();

type Text = heapless::String<LONGEST>;

/// The name that the scope gives itself (its product string).
static NAME: Mutex<CriticalSectionRawMutex, Option<Text>> = Mutex::new(None);

/// The name of the scope, if there is one.
pub fn name() -> Option<Text> {
    (SCOPE.try_get() == Some(true)).then(|| NAME.lock(|n| n.clone()).unwrap_or_default())
}

/// Asks the task to open the port, or to close it.
static REQUEST: Signal<CriticalSectionRawMutex, bool> = Signal::new();
/// The port was opened as asked.
static OPENED: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// Whether a program has the port open: what the scope sends is for it.
static OPEN: Watch<CriticalSectionRawMutex, bool, 1> = Watch::new();

/// How long the task may take to open the port.
const OPEN_TIMEOUT: Duration = Duration::from_secs(2);
/// How long the scope has to see a change of DTR. It drops what is left of
/// the program before then. hantek2xx2-fw up to v0.1.0 also ends the remote
/// mode without VBUS, at its next look at the cable, up to 50 ms later:
/// nothing is to be sent before.
const DTR_SETTLE: Duration = Duration::from_millis(100);
/// The time between two tries with a device that did not answer well.
const RETRY: Duration = Duration::from_secs(1);

/// Bytes of a packet at full speed.
const PACKET: usize = 64;
/// Packets the scope may send in one transfer. A shorter packet ends it.
const PACKETS: usize = 16;

/// CDC, 6.3.12: SET_CONTROL_LINE_STATE, and its bit for DTR.
const SET_CONTROL_LINE_STATE: u8 = 0x22;
const DTR: u16 = 1;
/// English (United States), the one language of embassy-usb.
const LANGUAGE: u16 = 0x0409;

#[derive(Debug)]
#[allow(dead_code, reason = "the fields are for the log")]
enum Error {
    Enumeration(EnumerationError),
    Host(HostError),
    Pipe(PipeError),
}

impl From<PipeError> for Error {
    fn from(e: PipeError) -> Self {
        Error::Pipe(e)
    }
}

/// Opens the port for a program: with DTR, by which the scope knows that a
/// new program is there and drops what was for the one before. False without
/// a scope.
pub async fn open() -> bool {
    if SCOPE.try_get() != Some(true) {
        return false;
    }
    OPENED.reset();
    REQUEST.signal(true);
    with_timeout(OPEN_TIMEOUT, OPENED.wait()).await.is_ok()
}

/// Closes the port.
pub fn close() {
    REQUEST.signal(false);
}

type Control<'d, A> = <A as UsbHostAllocator<'d>>::Pipe<pipe::Control, pipe::InOut>;

/// A string of the device, if it has one.
async fn string<'d, A: UsbHostAllocator<'d>>(
    control: &mut Control<'d, A>,
    index: u8,
) -> Result<Option<heapless::String<LONGEST>>, Error> {
    if index == 0 {
        return Ok(None);
    }
    let mut bytes = [0; LONGEST];
    let setup = SetupPacket::get_string_descriptor(index, LANGUAGE, LONGEST as u16);
    let n = control.control_in(&setup.to_bytes(), &mut bytes).await?;
    Ok(descriptor::string(&bytes[..n]))
}

/// Opens and closes the port as `REQUEST` asks.
async fn keep_dtr<'d, A: UsbHostAllocator<'d>>(
    control: &mut Control<'d, A>,
    interface: u8,
) -> Result<(), Error> {
    let mut dtr = false;
    let open = OPEN.sender();
    loop {
        let wanted = REQUEST.wait().await;
        open.send(false);
        TO_SCOPE.clear();
        FROM_SCOPE.clear();
        // Low first in any case: the scope sees a new program by the change.
        for level in [false, true] {
            if dtr == level || (level && !wanted) {
                continue;
            }
            let value = if level { DTR } else { 0 };
            let setup = SetupPacket::class_interface_out(
                SET_CONTROL_LINE_STATE,
                value,
                interface.into(),
                0,
            );
            control.control_out(&setup.to_bytes(), &[]).await?;
            dtr = level;
            Timer::after(DTR_SETTLE).await;
        }
        if wanted {
            open.send(true);
            OPENED.signal(());
        }
    }
}

/// Takes what the scope sends, also while no program is there: the scope
/// waits for each packet to be taken.
async fn receive<P: UsbPipe<pipe::Bulk, pipe::In>>(input: &mut P) -> Result<(), Error> {
    let mut open = OPEN.receiver().expect("one session at a time");
    let mut bytes = [0; PACKET * PACKETS];
    loop {
        let n = input.request_in(&mut bytes).await?;
        if open.try_get() != Some(true) {
            continue;
        }
        let mut rest = &bytes[..n];
        while !rest.is_empty() {
            // The program may be gone while the pipe is full.
            match select(open.changed_and(|open| !open), FROM_SCOPE.write(rest)).await {
                Either::First(_) => break,
                Either::Second(n) => rest = &rest[n..],
            }
        }
    }
}

async fn send<P: UsbPipe<pipe::Bulk, pipe::Out>>(output: &mut P) -> Result<(), Error> {
    let mut bytes = [0; PACKET];
    loop {
        let n = TO_SCOPE.read(&mut bytes).await;
        output.request_out(&bytes[..n], false).await?;
    }
}

/// Serves the device at the port until an error. One that is not a scope is
/// left alone.
async fn serve<'d, A: UsbHostAllocator<'d>>(
    bus: &BusHandle<'d, A>,
    speed: Speed,
) -> Result<(), Error> {
    let mut config = [0; 256];
    let (device, n) = bus
        .enumerate(BusRoute::Direct(speed), &mut config)
        .await
        .map_err(Error::Enumeration)?;
    let descriptor = &device.device_desc;
    log::info!(
        "usb: device {:04x}:{:04x}",
        descriptor.vendor_id,
        descriptor.product_id
    );

    let endpoint = |address: u8, direction, kind, size| {
        let address = EndpointAddress::from_parts((address & 0xf).into(), direction);
        EndpointInfo::new(address, kind, size, EndpointInterval::NONE)
    };
    let info = endpoint(
        0,
        Direction::In,
        EndpointType::Control,
        descriptor.max_packet_size0.into(),
    );
    let mut control = bus
        .alloc_pipe::<pipe::Control, pipe::InOut>(device.device_address, &info, device.split())
        .map_err(Error::Host)?;

    let manufacturer = string::<BusHandle<'d, A>>(&mut control, descriptor.manufacturer).await?;
    let product = string::<BusHandle<'d, A>>(&mut control, descriptor.product).await?;
    let serial = string::<BusHandle<'d, A>>(&mut control, descriptor.serial_number).await?;
    log::info!("usb: {manufacturer:?}, {product:?}, serial number {serial:?}");

    let ports = find_cdc_acm(&config[..n]);
    let (Some(ports), Some(MANUFACTURER)) = (ports, manufacturer.as_deref()) else {
        log::warn!("usb: not a scope with hantek2xx2-fw");
        return core::future::pending().await;
    };
    let CdcAcmInfo {
        comm_interface,
        bulk_in_ep,
        bulk_in_mps,
        bulk_out_ep,
        bulk_out_mps,
        ..
    } = ports;
    let info = endpoint(bulk_in_ep, Direction::In, EndpointType::Bulk, bulk_in_mps);
    let mut input = bus
        .alloc_pipe::<pipe::Bulk, pipe::In>(device.device_address, &info, device.split())
        .map_err(Error::Host)?;
    let info = endpoint(
        bulk_out_ep,
        Direction::Out,
        EndpointType::Bulk,
        bulk_out_mps,
    );
    let mut output = bus
        .alloc_pipe::<pipe::Bulk, pipe::Out>(device.device_address, &info, device.split())
        .map_err(Error::Host)?;

    NAME.lock(|n| *n = product);
    REQUEST.reset();
    SCOPE.sender().send(true);
    let session = select3(
        keep_dtr::<BusHandle<'d, A>>(&mut control, comm_interface),
        receive(&mut input),
        send(&mut output),
    );
    match session.await {
        Either3::First(r) | Either3::Second(r) | Either3::Third(r) => r,
    }
}

#[embassy_executor::task]
pub async fn run(mut usb: USB_FS<'static>, mut dp: GPIO20<'static>, mut dm: GPIO19<'static>) {
    loop {
        // All of it anew for each device: after an error this is what makes
        // the controller see a device that is still there.
        let state = BusState::new();
        let driver = Driver::new(Usb::new_fs(usb.reborrow(), dp.reborrow(), dm.reborrow()));
        let (mut controller, handle) = bus(driver, &state);
        let speed = controller.wait_for_connection().await;
        log::info!("usb: connected, {speed:?} speed");

        // The transfers learn of a pulled cable only while the events of the
        // port are waited for.
        match select(controller.wait_for_device_event(), serve(&handle, speed)).await {
            Either::First(event) => log::info!("usb: {event:?}"),
            Either::Second(Err(e)) => log::warn!("usb: {e:?}"),
            Either::Second(Ok(())) => {}
        }
        SCOPE.sender().send(false);
        OPEN.sender().send(false);
        TO_SCOPE.clear();
        FROM_SCOPE.clear();
        drop(controller);
        Timer::after(RETRY).await;
    }
}
