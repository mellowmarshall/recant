//! Functional model of the adiabatic engine array (issue #127, the
//! architecture of spec/engine/README.md).
//!
//! The array is a 2-D mesh of processing elements ([`config::Topology`]).
//! Each PE has 32 registers and issues one reversible word-level operation
//! ([`op::Op`]) per power-clock cycle from a static configuration of slots
//! ([`config::Config`]); all PEs advance in lockstep. Words move between
//! neighbours through link latches and cross the CMOS boundary at edge
//! ports. [`array::Array`] runs cycles forward and backward and checks the
//! schedule against the tick latencies of [`timing`]; [`controller::Engine`]
//! is the RISC-V controller's interface (configure, stream in, run, stream
//! out, counters, the memory map); [`image`] is the configuration format.
//! [`kernels`] maps CRC-32, ChaCha20, a Q15 FIR, a Q15 FFT and an INT8 GEMM
//! tile from `recant-workloads` onto the array, and [`report`] renders the
//! generated numbers of spec/engine/MODEL.md (per-kernel op mix and
//! utilisation, the timing and cell estimates, the tank and ballast budget
//! from `recant-sim`).

pub mod alu;
pub mod array;
pub mod cases;
pub mod cases_baseline;
pub mod cells;
pub mod config;
pub mod controller;
pub mod image;
pub mod kernels;
pub mod op;
pub mod report;
pub mod sched;
pub mod tank;
pub mod timing;
