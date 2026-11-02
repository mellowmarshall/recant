//! CRC-32 workload for the PicoRV32 baseline (#101), bare-metal RV32IM.
//!
//! The CRC-32 code is recant-workloads' own `crc32` module, compiled here
//! from its source file: recant-workloads as a whole needs `std` (its f64
//! kernels), but `crc32.rs` uses only `core`, so this crate includes that
//! one file as a module. No code is copied; the kernel that runs on the
//! core is the golden model itself.
//!
//! The program computes the CRC-32 of the two published check inputs and
//! stores each result to the testbench's result port, then stores the
//! done marker. The testbench (crates/recant-baseline/src/sim.rs)
//! compares the results with the golden values that the host computes
//! with `recant_workloads::crc32::checksum`.
#![no_std]
#![no_main]

#[path = "../../../recant-workloads/src/crc32.rs"]
#[allow(dead_code)]
mod crc32;

use core::panic::PanicInfo;
use core::ptr::write_volatile;

/// The testbench's result port: word 0 and 1 take the two CRCs.
const RESULT: usize = 0x1000_0000;
/// A store here ends the run; the value is the number of results.
const DONE: usize = 0x1000_0010;

/// The published check inputs (crates/recant-workloads/tests/standard_vectors.rs).
const INPUTS: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];

// Reset entry: clear every register (PicoRV32's register file has no reset,
// so the gate-level simulation would otherwise read X), set the stack
// pointer, run main, then stay in a loop.
core::arch::global_asm!(
    ".section .text.start, \"ax\"",
    ".globl _start",
    "_start:",
    ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "li x\\r, 0",
    ".endr",
    "la sp, _stack_top",
    "call main",
    "1: j 1b",
);

/// Port store; `core::hint::black_box` keeps the inputs opaque so the
/// compiler cannot fold the CRCs at build time.
fn store(addr: usize, value: u32) {
    // SAFETY: the testbench decodes these addresses as its result port;
    // they are word-aligned and outside the program's memory.
    unsafe { write_volatile(addr as *mut u32, value) }
}

#[unsafe(no_mangle)]
extern "C" fn main() {
    for (i, input) in INPUTS.iter().enumerate() {
        let data = core::hint::black_box(*input);
        store(RESULT + 4 * i, crc32::checksum(data));
    }
    store(DONE, INPUTS.len() as u32);
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}
