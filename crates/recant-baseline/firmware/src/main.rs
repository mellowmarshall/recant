//! CRC-32 workload for the PicoRV32 baseline (#101), bare-metal RV32IM.
//!
//! The CRC-32 code is recant-workloads' own `crc32` module, compiled here
//! from its source file: recant-workloads as a whole needs `std` (its f64
//! kernels), but `crc32.rs` uses only `core`, so this crate includes that
//! one file as a module. No code is copied; the kernel that runs on the
//! core is the golden model itself. The inputs come from `inputs.rs`,
//! which recant-baseline also includes for its golden results.
//!
//! The program computes the CRC-32 of the two published check inputs and
//! stores each result to the testbench's result port, then stores the
//! done marker. The testbench (crates/recant-baseline/src/sim.rs)
//! compares the results with the golden values that the host computes
//! with `recant_workloads::crc32::checksum`.
//!
//! Only the `rv32` module (entry, the one port store, panic handler) is
//! specific to `riscv32`. On any other target this is a `std` program
//! that prints the stores it would make, so the workspace checks on the
//! host compile and lint the CRC path and the port sequence that the
//! firmware runs (#107).
#![cfg_attr(target_arch = "riscv32", no_std, no_main)]

#[path = "../../../recant-workloads/src/crc32.rs"]
#[allow(dead_code)]
mod crc32;
mod inputs;
mod memory_map;

use inputs::INPUTS;
use memory_map::{DONE, MEMORY_BYTES, RESULT, RESULT_WORDS};

// The testbench holds every result, and its ports are outside the RAM.
const _: () = assert!(INPUTS.len() <= RESULT_WORDS && MEMORY_BYTES <= RESULT);

/// Compute the CRC-32 of each input and store it with `store(addr,
/// value)` to word `i` of the result port, then store the number of
/// results to the done port. `core::hint::black_box` keeps the inputs
/// opaque so the compiler cannot fold the CRCs at build time.
fn report(mut store: impl FnMut(usize, u32)) {
    for (i, input) in INPUTS.iter().enumerate() {
        let data = core::hint::black_box(*input);
        store(RESULT + 4 * i, crc32::checksum(data));
    }
    store(DONE, INPUTS.len() as u32);
}

/// The host build: print each store the firmware makes.
#[cfg(not(target_arch = "riscv32"))]
fn main() {
    report(|addr, value| println!("store {addr:#x} <- {value:#010x}"));
}

/// The bare-metal parts: reset entry, the port store, the panic handler.
#[cfg(target_arch = "riscv32")]
#[allow(unsafe_code)]
mod rv32 {
    // Reset entry: clear every register (PicoRV32's register file has no
    // reset, so the gate-level simulation would otherwise read X), set
    // the stack pointer, run main, then stay in a loop.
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

    #[unsafe(no_mangle)]
    extern "C" fn main() {
        // SAFETY: the testbench decodes the port addresses; they are
        // word-aligned and outside the program's memory.
        super::report(|addr, value| unsafe { core::ptr::write_volatile(addr as *mut u32, value) });
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        loop {}
    }
}
