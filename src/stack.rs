//! How much of the stack of the main task was never used. The code in SRAM
//! (`link.x`) takes its room from it.

use core::ptr::addr_of;

unsafe extern "C" {
    static _stack_start_cpu0: u32;
    static _stack_end_cpu0: u32;
}

const PAINT: u32 = 0x5aa5_c33c;
/// The end of the stack with the word that esp-rtos watches, at 60 bytes
/// (`stack-guard-offset` of esp-hal).
const GUARD: usize = 128;
/// Below the frame of the caller: may be in use.
const MARGIN: usize = 1024;

fn bottom() -> usize {
    addr_of!(_stack_end_cpu0) as usize + GUARD
}

/// To be called first of all.
pub fn paint() {
    let here = 0u32;
    let end = (addr_of!(here) as usize - MARGIN) & !3;
    for at in (bottom()..end).step_by(4) {
        // Safety: the stack below this function is not in use.
        unsafe { (at as *mut u32).write_volatile(PAINT) };
    }
}

/// The bytes that were never used since the start.
pub fn free() -> usize {
    let top = addr_of!(_stack_start_cpu0) as usize;
    (bottom()..top)
        .step_by(4)
        // Safety: aligned, and inside the stack.
        .take_while(|&at| unsafe { (at as *const u32).read_volatile() } == PAINT)
        .count()
        * 4
}
