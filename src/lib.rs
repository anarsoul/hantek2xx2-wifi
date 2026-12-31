//! The parts of the bridge that do not touch the hardware. Their tests run
//! on the computer, see "Commands" in `AGENTS.md`.

#![cfg_attr(not(test), no_std)]

pub mod battery;
pub mod descriptor;
pub mod dhcp;
pub mod dns;
pub mod http;
pub mod idle;
pub mod image;
pub mod mss;
pub mod network;
pub mod page;
pub mod status;
pub mod token;
pub mod trial;
pub mod websocket;
