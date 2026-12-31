//! The radio as the network stack sees it, with short TCP segments.

use core::task::Context;

use bridge::mss;
use embassy_net_driver::{Capabilities, Driver, HardwareAddress, LinkState, RxToken};
use esp_radio::wifi::Interface;

/// Bytes of a TCP segment that the bridge sends: a packet of 552 bytes with
/// its headers. The transmitter runs at little power, and long frames were
/// lost with the antenna the wrong way round, see `PLAN.md`.
const SEGMENT: u16 = 512;

pub struct Radio(pub Interface);

pub struct Received<T>(T);

impl<T: RxToken> RxToken for Received<T> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, f: F) -> R {
        self.0.consume(|frame| {
            mss::clamp(frame, SEGMENT);
            f(frame)
        })
    }
}

impl Driver for Radio {
    type RxToken<'a> = Received<<Interface as Driver>::RxToken<'a>>;
    type TxToken<'a> = <Interface as Driver>::TxToken<'a>;

    fn receive(&mut self, cx: &mut Context) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let (rx, tx) = Driver::receive(&mut self.0, cx)?;
        Some((Received(rx), tx))
    }

    fn transmit(&mut self, cx: &mut Context) -> Option<Self::TxToken<'_>> {
        Driver::transmit(&mut self.0, cx)
    }

    fn link_state(&mut self, cx: &mut Context) -> LinkState {
        Driver::link_state(&mut self.0, cx)
    }

    fn capabilities(&self) -> Capabilities {
        Driver::capabilities(&self.0)
    }

    fn hardware_address(&self) -> HardwareAddress {
        Driver::hardware_address(&self.0)
    }
}
