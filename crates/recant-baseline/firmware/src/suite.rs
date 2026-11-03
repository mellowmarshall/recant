//! The workload suite: which kernel runs on which inputs, and the order of
//! its result words. The one source for the firmware (`firmware/src/main.rs`)
//! and for recant-baseline's golden results (`recant_baseline::suite`),
//! which both include this file; `crate::kernels` is the kernels' own
//! source in the firmware and the recant-workloads crate on the host.

use crate::inputs;
use crate::kernels::{adler32, crc32, pid};
use core::hint::black_box;

/// A workload: it gives each result word to its argument, in order.
pub type Workload = fn(&mut dyn FnMut(u32));

/// The workloads, by index (the value of the testbench's select port):
/// name and body. `black_box` keeps the inputs opaque so the compiler
/// cannot fold the results at build time.
pub const WORKLOADS: [(&str, Workload); 3] = [
    ("crc32", |emit| {
        for i in inputs::CRC32 {
            emit(crc32::checksum(black_box(i)));
        }
    }),
    ("adler32", |emit| {
        for i in inputs::ADLER32 {
            emit(adler32::checksum(black_box(i)));
        }
    }),
    ("pid", pid_loop),
];

/// The workloads' names, as [`WORKLOADS`]. The bare-metal build runs the
/// index it reads and never names one.
#[cfg_attr(target_arch = "riscv32", allow(dead_code))]
pub const NAMES: [&str; WORKLOADS.len()] = {
    let mut n = [""; WORKLOADS.len()];
    let mut i = 0;
    while i < n.len() {
        n[i] = WORKLOADS[i].0;
        i += 1;
    }
    n
};

/// Run workload `index` of [`WORKLOADS`], giving each result word to
/// `emit` in order; an unknown index emits nothing.
pub fn run(index: usize, mut emit: impl FnMut(u32)) {
    if let Some((_, w)) = WORKLOADS.get(index) {
        w(&mut emit);
    }
}

/// The setpoint of sample `n` ([`inputs::PID_SETPOINTS`]).
fn setpoint(n: usize) -> i16 {
    inputs::PID_SETPOINTS
        .iter()
        .rev()
        .find(|&&(from, _)| n >= from)
        .map_or(0, |&(_, r)| r)
}

/// The PID loop ([`inputs::PID_GAINS_Q16`] and the rest): each pair of
/// outputs `u[2k]`, `u[2k+1]` is one word, `u[2k]` in the low half.
fn pid_loop(emit: &mut dyn FnMut(u32)) {
    let [kp, ki, kd] = inputs::PID_GAINS_Q16;
    let (lo, hi) = inputs::PID_OUTPUT;
    let mut c = pid::PidQ15::new(pid::GainsQ16 { kp, ki, kd }, lo, hi);
    let mut y = 0i16;
    let mut low = None;
    for n in 0..inputs::PID_SAMPLES {
        let u = c.step(black_box(setpoint(n)), y);
        let step = (i32::from(u) - i32::from(y)) >> inputs::PID_PLANT_SHIFT;
        y = (i32::from(y) + step) as i16;
        match low.take() {
            None => low = Some(u),
            Some(l) => emit(u32::from(l as u16) | (u32::from(u as u16) << 16)),
        }
    }
    if let Some(l) = low {
        emit(u32::from(l as u16));
    }
}
