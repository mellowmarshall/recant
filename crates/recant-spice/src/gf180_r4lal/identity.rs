#![doc = "Canonical unrounded run-identity hashes and exact logic-check count computation."]

use std::fmt::Write;

use super::SCHEMA;
use super::pdk::{
    DESIGN_NGSPICE_SHA256, GF180_PINNED_COMMIT, SM141064_NGSPICE_SHA256, SMBB000149_NGSPICE_SHA256,
    sha256_hex,
};
use super::spec::{CmosControlSpec, DriveKind, R4lalSpec};

fn fbits(v: f64) -> u64 {
    if v == 0.0 {
        0.0f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[doc = "Compute the exact integer count of sampled logic checks emitted for a validated R4lalSpec."]
pub fn expected_check_count(spec: &R4lalSpec) -> usize {
    let period = 1.0 / spec.freq_hz;
    let tick = 0.25 * period;
    let (step, _) = spec.tran_steps_s();
    let t_stop = spec.expected_stop_s();
    let t_shift = if spec.has_pause() { 50.0e-6 } else { 0.0 };
    let rev_limit = match spec.drive {
        DriveKind::IdealFlatTop {
            reverse_at_cycle: Some(rev),
            ..
        } => Some((rev as f64) * period - 50.0e-9),
        _ => None,
    };
    let mut n_checks = 0usize;
    for cyc in spec.check_cycles() {
        for stage in 0..4usize {
            let n_pairs = spec.topology.stage_pair_count(stage);
            for dt_ticks in [1.5, 3.5] {
                let ts = ((cyc * 4 + stage) as f64 + dt_ticks) * tick + t_shift;
                if ts > t_stop - 2.0 * step {
                    continue;
                }
                if rev_limit.is_some_and(|lim| ts > lim) {
                    continue;
                }
                n_checks += n_pairs * 2;
            }
        }
    }
    n_checks
}

#[doc = "Canonical 16-hex-character SHA-256 identity binding every unrounded R4LAL parameter and pinned PDK digest."]
pub fn r4lal_run_id(spec: &R4lalSpec) -> String {
    let mut buf = String::with_capacity(512);
    let _ = writeln!(
        buf,
        "r4lal|{SCHEMA}|{GF180_PINNED_COMMIT}|{DESIGN_NGSPICE_SHA256}|{SM141064_NGSPICE_SHA256}|{SMBB000149_NGSPICE_SHA256}"
    );
    let _ = writeln!(
        buf,
        "{}|{}|{:016x}|{:016x}|{}|{:016x}|{}|{}|{:016x}|{}|{}|{}|{:?}",
        spec.name,
        spec.topology.id(),
        fbits(spec.vdd_v),
        fbits(spec.freq_hz),
        spec.corner.lib_name(),
        fbits(spec.temp_c),
        spec.rings,
        spec.init_word,
        fbits(spec.wire_cap_ff),
        spec.total_cycles,
        spec.measure_start_cycle,
        spec.measure_end_cycle,
        spec.mc_seed
    );
    match spec.drive {
        DriveKind::IdealFlatTop {
            paired_skew_frac,
            reverse_at_cycle,
            pause_injection_na,
        } => {
            let _ = writeln!(
                buf,
                "ideal|{:016x}|{:?}|{:?}",
                fbits(paired_skew_frac),
                reverse_at_cycle,
                pause_injection_na.map(fbits)
            );
        }
        DriveKind::SingleBatterySplitDivider(t) => {
            let _ = writeln!(
                buf,
                "tank|{:016x}|{:?}|{:016x}|{:016x}|{:016x}|{:016x}|{:016x}|{:016x}|{:016x}",
                fbits(t.inductor_q),
                t.rf_srf_hz.map(fbits),
                fbits(t.pad_cap_f),
                fbits(t.split_cap_f),
                fbits(t.split_res_ohm),
                fbits(t.sustainer_wn_um),
                fbits(t.pulse_width_s),
                fbits(t.shoulder_deg),
                fbits(t.l_perturb_frac)
            );
        }
    }
    sha256_hex(buf.as_bytes())[..16].to_string()
}

#[doc = "Canonical 16-hex-character SHA-256 identity binding every unrounded CMOS control parameter and pinned PDK digest."]
pub fn cmos_run_id(spec: &CmosControlSpec) -> String {
    let payload = format!(
        "cmos|{SCHEMA}|{GF180_PINNED_COMMIT}|{DESIGN_NGSPICE_SHA256}|{SM141064_NGSPICE_SHA256}|{SMBB000149_NGSPICE_SHA256}|{}|{:016x}|{:016x}|{}|{:016x}|{:016x}",
        spec.name,
        fbits(spec.vdd_v),
        fbits(spec.freq_hz),
        spec.corner.lib_name(),
        fbits(spec.temp_c),
        fbits(spec.wire_cap_ff),
    );
    sha256_hex(payload.as_bytes())[..16].to_string()
}
