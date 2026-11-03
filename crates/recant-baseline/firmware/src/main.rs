//! The workload suite for the PicoRV32 baseline (#101, #109), bare-metal
//! RV32IM.
//!
//! One image holds every workload of `suite.rs` (CRC-32, Adler-32, a
//! closed-loop PID), each compiled from recant-workloads' own source
//! (`kernels.rs`). At reset the program reads the testbench's select port
//! to learn which workload to run, stores each result word to the result
//! port, then stores the number of results to the done port. The testbench
//! (crates/recant-baseline/src/sim.rs) prints them, and recant-baseline's
//! summary compares them with the golden values that the host computes
//! with the same `suite.rs` over the recant-workloads crate.
//!
//! Only the `rv32` module (entry, the port load and stores, panic handler)
//! is specific to `riscv32`. On any other target this is a `std` program
//! that prints the stores each workload would make, so the workspace
//! checks on the host compile and lint the kernels and the port sequence
//! that the firmware runs (#107).
#![cfg_attr(target_arch = "riscv32", no_std, no_main)]

mod inputs;
// recant-workloads' sources, linted in their own crate as a library: here
// their unused items are dead, and clippy reads `GainsQ16::to_f64(&self)`,
// public API there, as a private method
#[allow(dead_code, clippy::wrong_self_convention)]
mod kernels;
mod memory_map;
mod suite;

use memory_map::{DONE, MEMORY_BYTES, RESULT, SELECT};

// The ports are outside the RAM.
const _: () = assert!(MEMORY_BYTES <= RESULT && RESULT < DONE && DONE < SELECT);

/// Read the workload index with `load(SELECT)` and run that workload of
/// `suite::NAMES`: store result word `i` with `store(RESULT + 4 i, value)`,
/// then the number of results to the done port. The port accesses are
/// the two closures, so that only they are specific to the bare-metal
/// build.
fn report(load: impl FnOnce(usize) -> u32, mut store: impl FnMut(usize, u32)) {
    let index = load(SELECT) as usize;
    let mut n = 0;
    suite::run(index, |value| {
        store(RESULT + 4 * n, value);
        n += 1;
    });
    store(DONE, n as u32);
}

/// The host build: print each store of each workload.
#[cfg(not(target_arch = "riscv32"))]
fn main() {
    for (index, name) in suite::NAMES.iter().enumerate() {
        println!("{name} (select {index}):");
        report(
            |_| index as u32,
            |addr, value| println!("store {addr:#x} <- {value:#010x}"),
        );
    }
}

/// The bare-metal parts: reset entry, the port accesses, the panic handler.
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
        super::report(
            |addr| unsafe { core::ptr::read_volatile(addr as *const u32) },
            |addr, value| unsafe { core::ptr::write_volatile(addr as *mut u32, value) },
        );
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        loop {}
    }
}
