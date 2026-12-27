//! Consolidated integration tests for `recant-core-model`.

#[path = "../support/mod.rs"]
mod support;

mod arx256;
mod bundle;
mod chacha;
mod chacha_reg;
#[path = "../../../recant-lawgen/tests/kernels/compiled.rs"]
mod compiled_laws;
mod dual;
mod emulator;
mod energy;
mod front;
mod front_measured;
mod lifted;
mod pass3_slice2_3;
mod pass3_stagger;
mod recovery;
mod smt_laws;
mod smt_sweep;
mod spatial_cluster;
mod stop;
mod table_crc;
mod table_rom;
mod trace;
mod trace_laws;
mod workload_suite;
