//! Consolidated integration tests for `recant-engine`.

/// The label of every figure at the stage-2 set `name`: CALIBRATED with
/// the gate closed at 10 MHz, UNCALIBRATED with it open at 1 MHz (#23).
pub fn want_label(name: &str) -> String {
    match name {
        "stage2-10MHz" => format!("CALIBRATED ({name}, sim inputs; gate closed)"),
        _ => format!("UNCALIBRATED ({name}, sim inputs; gate open)"),
    }
}

/// Whether a `| stage2-… |` table line carries its own set's label.
pub fn line_has_label(line: &str) -> bool {
    let name = line.split('|').nth(1).unwrap_or("").trim();
    line.contains(&format!("| {} ", want_label(name)))
}

mod apps;
mod apps_onnx;
mod apps_qgemm;
mod apps_report;
mod array;
mod arx256;
mod fft;
mod gals_fft;
mod gals_wdm;
mod grid_harmonic;
mod hetero_exec;
mod hetero_report;
mod hotpaths;
mod hybrid_codesign;
mod hybrid_partition;
mod kernels;
mod ledger;
mod map;
mod map_ekf;
mod map_fft;
mod map_guarded_call;
mod map_if;
mod map_loop;
mod map_loop_batch;
mod map_mem;
mod map_mem_c99;
mod map_ops;
mod map_refuse;
mod map_spread;
mod map_spread_if;
mod map_stdlib;
mod map_stdlib_dsp;
mod map_suite;
mod map_telemetry;
mod parity;
mod photonic_bench;
mod pool_add;
mod requant;
mod reversibility;
mod spatial_bridge;
mod spatial_fabric;
mod spatial_fabric_report;
mod tank_trace;
mod timing;
