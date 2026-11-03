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
//! All the Rust code compiles on every target, so the workspace checks on
//! the host compile and lint it (#107, #117): the port sequence, the
//! volatile port accesses (`mmio::Mmio`) and the reset entry
//! ([`firmware_main`]). On the host the program is a `std` program that
//! prints the stores each workload would make ([`Console`]). Only the
//! `rv32` module is specific to `riscv32`: the startup assembly and the
//! panic handler, which cannot exist in a `std` host program.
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

/// The testbench's ports, as the firmware sees them (`memory_map`).
trait Ports {
    /// Load the select port: the index of the workload to run.
    fn select(&mut self) -> u32;
    /// Store result word `i` (`i < RESULT_WORDS`) to the result port.
    fn result(&mut self, i: usize, value: u32);
    /// Store the number of results to the done port, which ends the run.
    fn done(&mut self, n: u32);
}

/// Read the workload index from the select port and run that workload of
/// `suite::NAMES`: store each result word in order, then the number of
/// results.
fn report(ports: &mut impl Ports) {
    let index = ports.select() as usize;
    let mut n = 0;
    suite::run(index, |value| {
        ports.result(n, value);
        n += 1;
    });
    ports.done(n as u32);
}

/// The bare-metal ports. Only `Mmio::new` makes one, so its contract
/// covers every access.
#[allow(unsafe_code)]
mod mmio {
    use super::Ports;
    use crate::memory_map::{DONE, RESULT, RESULT_WORDS, SELECT};

    /// Volatile word accesses at the port addresses, which the testbench
    /// decodes.
    pub(super) struct Mmio(());

    impl Mmio {
        /// # Safety
        ///
        /// Only on the PicoRV32 testbench, whose memory map is
        /// `memory_map`, and only if each `result(i, _)` call on the value
        /// has `i < RESULT_WORDS`. `report` makes one call per result word
        /// of a workload, and recant-baseline's `results_fit_the_testbench`
        /// test checks that no workload of the suite has more.
        pub(super) unsafe fn new() -> Self {
            Self(())
        }
    }

    impl Ports for Mmio {
        fn select(&mut self) -> u32 {
            // SAFETY: `new`'s contract: the select port is a word-aligned
            // port of the testbench.
            unsafe { core::ptr::read_volatile(SELECT as *const u32) }
        }

        fn result(&mut self, i: usize, value: u32) {
            debug_assert!(i < RESULT_WORDS);
            // SAFETY: `new`'s contract: `i < RESULT_WORDS`, so the address
            // is a word-aligned result port.
            unsafe { core::ptr::write_volatile((RESULT + 4 * i) as *mut u32, value) }
        }

        fn done(&mut self, n: u32) {
            // SAFETY: `new`'s contract: the done port is a word-aligned
            // port of the testbench.
            unsafe { core::ptr::write_volatile(DONE as *mut u32, n) }
        }
    }
}

/// The reset entry: `_start` (the `rv32` module) calls it by this name.
/// On the host it is compiled, linted and exported but never called.
///
/// # Safety
///
/// Only on the PicoRV32 testbench, from `_start`.
// `no_mangle` is an unsafe attribute: no other item in the link may
// export the name `firmware_main`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
unsafe extern "C" fn firmware_main() {
    // SAFETY: this function's contract (the testbench); `report` stays
    // within the result ports (`Mmio::new`).
    report(&mut unsafe { mmio::Mmio::new() });
}

/// The host ports: the select port reads a fixed index; each store is
/// printed.
#[cfg(not(target_arch = "riscv32"))]
struct Console(u32);

#[cfg(not(target_arch = "riscv32"))]
impl Ports for Console {
    fn select(&mut self) -> u32 {
        self.0
    }

    fn result(&mut self, i: usize, value: u32) {
        println!("store {:#x} <- {value:#010x}", RESULT + 4 * i);
    }

    fn done(&mut self, n: u32) {
        println!("store {DONE:#x} <- {n:#010x}");
    }
}

/// The host build: print each store of each workload.
#[cfg(not(target_arch = "riscv32"))]
fn main() {
    for (index, name) in suite::NAMES.iter().enumerate() {
        println!("{name} (select {index}):");
        report(&mut Console(index as u32));
    }
}

/// What a `std` host target cannot hold: the bare-metal startup and panic
/// handler. Neither holds logic.
#[cfg(target_arch = "riscv32")]
#[allow(unsafe_code)] // `global_asm!`, which has no item-level allow
mod rv32 {
    // Reset entry: clear every register (PicoRV32's register file has no
    // reset, so the gate-level simulation would otherwise read X), set
    // the stack pointer, run `firmware_main`, then stay in a loop.
    // RISC-V assembly: it does not assemble for the host.
    core::arch::global_asm!(
        ".section .text.start, \"ax\"",
        ".globl _start",
        "_start:",
        ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
        "li x\\r, 0",
        ".endr",
        "la sp, _stack_top",
        "call firmware_main",
        "1: j 1b",
    );

    // A `no_std` program must define it; a `std` host program must not.
    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        loop {}
    }
}
