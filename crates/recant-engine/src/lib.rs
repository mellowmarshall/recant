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
//! [`kernels`] maps CRC-32, ChaCha20, a Q15 FIR, a Q15 FFT, an INT8 GEMM
//! tile and an IEEE 519 harmonic detector from `recant-workloads` onto
//! the array, and [`report`] renders the
//! generated numbers of spec/engine/MODEL.md (per-kernel op mix and
//! utilisation, the timing, the characterized 2LAL energy ledger of
//! [`ledger`] against Baseline A, and the tank-load trace of
//! [`tank_trace`]). [`map`] maps straight-line R-MIR programs and
//! structured `if`s onto the edge PEs automatically, one PE or a cluster
//! of neighbouring edge PEs a lane (slices 1 to 5 of the mapper, #32).
//! [`apps_orbital`] (App A, #42) and [`apps_stack3d`] (App B, #43) put
//! the report kernels' ledgers through `recant-sim`'s orbital radiator
//! and 3D-stack models. [`apps_grid`] (App 1, #45, with the IEEE 519
//! harmonic detector of [`apps_grid_harmonic`]) and [`apps_vib`]
//! (App 3, #48) price an app's kernels per grid cycle or inference
//! against Baseline A, with the #18 bank tank of [`apps_tank`];
//! [`apps_vib_onnx`] (#951) runs App 3 with a real ONNX QDQ model and
//! ONNX Runtime's exact requantization; [`apps_lanes`] runs both apps'
//! pooling and residual `Add` stages on the array; [`apps_report`]
//! renders all of them into spec/engine/APPS.md.
//! [`arx256`] is a research-only ARX block permutation (#1056) made for
//! a constant rail load, its provenance marked by [`cipher`] beside RFC
//! 8439 ChaCha20's (`vetted`).
//! [`counters`] holds what a run did; [`stages`], [`prices`] and
//! [`ledger`] price it from the measured tables of `recant-energy`.

pub mod alu;
pub mod apps_grid;
pub mod apps_grid_harmonic;
pub mod apps_lanes;
pub mod apps_orbital;
pub mod apps_report;
pub mod apps_stack3d;
pub mod apps_tank;
pub mod apps_vib;
pub mod apps_vib_onnx;
pub mod apps_vib_onnx_stages;
pub mod array;
pub mod arx256;
pub mod baseline;
pub mod cases;
pub mod cases_baseline;
pub mod cipher;
pub mod config;
pub mod controller;
pub mod counters;
/// Bounded, reversible single-producer single-consumer channels.
pub mod gals_channel;
/// Deterministic edge scheduling for independently clocked arrays.
pub mod gals_exec;
/// Portability checks on the automatically mapped eight-point Q15 FFT.
pub mod gals_fft_demo;
mod gals_island;
mod gals_render;
/// Electrical and optical crossings and their analytical costs.
pub mod gals_wdm;
pub mod hetero_bridge;
pub mod hetero_exec;
mod hetero_kernels;
mod hetero_render;
pub mod hetero_report;
pub mod hybrid_partition;
pub mod hybrid_report;
pub mod image;
pub mod kernels;
pub mod ledger;
/// The automatic mapper (slices 1 to 5): straight-line R-MIR and
/// structured `if`s onto edge PEs, and straight-line R-MIR that does not
/// fit one PE onto clusters of neighbouring edge PEs.
pub mod map;
pub mod op;
pub mod optical_map;
pub mod photonic_bench;
pub mod prices;
pub mod report;
pub mod report_energy;
pub mod sched;
/// Checked spatial MIR and inference traces on the timed GALS fabric.
pub mod spatial_bridge;
/// Unified 4-link physical spatial channel fabric and commit-horizon tracking.
pub mod spatial_fabric;
/// Workload-driven GALS activity and coupled physical signoff.
pub mod spatial_thermal;
pub mod stages;
pub mod tank_trace;
pub mod timing;
