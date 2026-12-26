//! Hybrid hardware mapper for reversible kernels onto 2LAL/S2LAL adiabatic tiles
//! and photonic Clements MZI meshes.
//!
//! Consumes `recant-engine` workload cases, `recant-engine::map` layout telemetry,
//! calibrated stage-2 2LAL ledgers, and `recant_sim::optical_budget`.

mod types;

use recant_sim::optical_budget::{
    ModulatorTech, OpticalBudgetConfig, clements_mzi_count, evaluate_optical_budget,
};

use crate::baseline;
use crate::cases::{Case, all};
use crate::counters::Counters;
use crate::ledger::{Ledger, Mode, Shape, issued_se};
use crate::map::{MapTelemetry, Mapped};
use crate::op::Class;
use crate::prices::{Prices, Tables};

pub use types::{
    AdiabaticTileMapping, CmosReferenceMetrics, HybridKernelMapping, HybridTarget,
    PhotonicMeshMapping,
};

fn total_issued_ops(k: &Counters) -> u64 {
    let sum_act =
        |a: &crate::counters::Activity| -> u64 { Class::ALL.iter().map(|&c| a.of(c)).sum() };
    (sum_act(&k.forward) + sum_act(&k.backward)).max(1)
}

/// Infer Clements optical mode count `N` and linear-unitary affinity from a kernel profile.
pub fn infer_photonic_profile(kernel_key: &str, vars_or_tiles: usize) -> (usize, bool) {
    match kernel_key {
        "fft" => (16, true),
        "fir" => (16, true),
        "gemm" => (8, true),
        "crc32" => (8, false),
        "chacha20" | "chacha20-qr" => (8, false),
        _ => {
            let modes = vars_or_tiles.clamp(2, 16);
            let even_modes = if modes.is_multiple_of(2) {
                modes
            } else {
                modes + 1
            };
            (even_modes, false)
        }
    }
}

/// Map a Clements unitary mesh of `mode_count` modes onto a photonic hardware budget `[I]`.
///
/// `kernel_ops` is the total reversible operation count used to compute pipelined
/// `kernel_passes = ceil(kernel_ops / mzi_count)` and full-kernel `kernel_latency_s`.
pub fn map_photonic_mesh(
    mode_count: usize,
    tech: ModulatorTech,
    f_sym_hz: f64,
    kernel_ops: u64,
    linear_reversible_fit: bool,
) -> Result<PhotonicMeshMapping, String> {
    let cfg = OpticalBudgetConfig::clements_unitary(tech, mode_count, f_sym_hz);
    let mzi_count = clements_mzi_count(mode_count, mode_count).map_err(|e| e.to_string())?;
    let m = evaluate_optical_budget(&cfg).map_err(|e| e.to_string())?;
    let kernel_passes = kernel_ops.div_ceil(mzi_count as u64).max(1);
    let kernel_latency_s = m.latency_s + ((kernel_passes - 1) as f64) / f_sym_hz;
    if !kernel_latency_s.is_finite() {
        return Err("photonic kernel latency overflowed finite f64 range".into());
    }
    Ok(PhotonicMeshMapping {
        mode_count,
        mzi_count,
        optical_depth: m.optical_depth,
        modulator_tech: tech,
        insertion_loss_db: m.total_loss_db,
        laser_wallplug_w: m.p_laser_wallplug_w,
        heater_tuning_w: m.p_tuning_w,
        total_power_w: m.p_total_w,
        energy_per_op_j: m.e_op_j,
        latency_s: m.latency_s,
        kernel_passes,
        kernel_latency_s,
        unitary_fidelity: m.unitary_fidelity,
        snr_db: m.snr_db,
        throughput_ops_per_s: m.throughput_ops_per_s,
        area_proxy_mm2: m.area_proxy_mm2,
        linear_reversible_fit,
        provenance_tag: "[I]",
    })
}

/// Deterministic hybrid target selector across adiabatic 2LAL tiles and photonic Clements meshes.
pub fn select_hybrid_target(
    ad: &AdiabaticTileMapping,
    si: &PhotonicMeshMapping,
    ln: &PhotonicMeshMapping,
) -> (HybridTarget, String) {
    if !ln.linear_reversible_fit && !si.linear_reversible_fit {
        return (
            HybridTarget::Adiabatic2Lal,
            "Nonlinear/bitwise reversible kernel: digital 2LAL tiles avoid optical E/O nonlinearity overhead"
                .into(),
        );
    }
    let ln_full_win = ln.linear_reversible_fit
        && ln.unitary_fidelity >= 0.90
        && ln.energy_per_op_j < ad.energy_per_op_j
        && ln.kernel_latency_s < ad.cycle_latency_s;
    let si_full_win = si.linear_reversible_fit
        && si.unitary_fidelity >= 0.90
        && si.energy_per_op_j < ad.energy_per_op_j
        && si.kernel_latency_s < ad.cycle_latency_s;
    match (ln_full_win, si_full_win) {
        (true, true) => {
            if si.energy_per_op_j < ln.energy_per_op_j {
                return (
                    HybridTarget::PhotonicThermoOptic,
                    "Linear-unitary kernel: thermo-optic Si Clements beats LiNbO3 and 2LAL on energy/op and latency at >=0.90 fidelity"
                        .into(),
                );
            }
            return (
                HybridTarget::PhotonicElectroOptic,
                "Linear-unitary kernel: LiNbO3 Clements beats 2LAL on energy/op and latency at >=0.90 fidelity"
                    .into(),
            );
        }
        (true, false) => {
            return (
                HybridTarget::PhotonicElectroOptic,
                "Linear-unitary kernel: LiNbO3 Clements beats 2LAL on energy/op and latency at >=0.90 fidelity"
                    .into(),
            );
        }
        (false, true) => {
            return (
                HybridTarget::PhotonicThermoOptic,
                "Linear-unitary kernel: thermo-optic Si Clements beats 2LAL on energy/op and latency at >=0.90 fidelity"
                    .into(),
            );
        }
        (false, false) => {}
    }
    let faster_mesh = (ln.linear_reversible_fit
        && ln.unitary_fidelity >= 0.85
        && ln.kernel_latency_s < ad.cycle_latency_s)
        || (si.linear_reversible_fit
            && si.unitary_fidelity >= 0.85
            && si.kernel_latency_s < ad.cycle_latency_s);
    if faster_mesh {
        return (
            HybridTarget::HybridPartition,
            "Linear-unitary kernel: photonic inner mesh cuts kernel latency while 2LAL handles control and low-power mode"
                .into(),
        );
    }
    (
        HybridTarget::Adiabatic2Lal,
        "2LAL adiabatic tiles win on energy/op and exact digital fidelity".into(),
    )
}

/// Map a finished engine benchmark [`Case`] onto both 2LAL adiabatic tiles and photonic Clements meshes.
pub fn map_case_hybrid(
    case: &Case,
    prices: &Prices,
    f_sym_hz: f64,
) -> Result<HybridKernelMapping, String> {
    if !(f_sym_hz.is_finite() && f_sym_hz > 0.0) {
        return Err("f_sym_hz must be finite and positive".into());
    }
    let eng = &case.run.engine;
    let counters = eng.counters();
    let shape = Shape::of(eng.array().config());
    let etas = prices.etas();
    let eta = etas[etas.len() / 2];
    let clocked = Ledger::of(counters, &shape, prices, eta, Mode::Clocked).total();
    let gated = Ledger::of(counters, &shape, prices, eta, Mode::Gated).total();
    let cycles = (counters.cycles + counters.backward_cycles).max(1);
    let issued_ops = total_issued_ops(counters);
    let issued_se_total = issued_se(&counters.forward) + issued_se(&counters.backward);
    let mid_energy = 0.5 * (clocked.0 + clocked.1);
    let hops = u128::from(counters.forward.link_words) + u128::from(counters.backward.link_words);
    let adiabatic_2lal = AdiabaticTileMapping {
        tile_count: shape.pes,
        mesh_wirelength_hops: hops,
        max_channel_congestion: hops.div_ceil(u128::from(shape.link_latches.max(1))),
        issued_ops,
        issued_stage_equivalents: issued_se_total,
        cycles,
        clock_hz: prices.hz,
        tank_recovery_eta: eta,
        clocked_energy_j_lo: clocked.0,
        clocked_energy_j_hi: clocked.1,
        gated_energy_j_lo: gated.0,
        gated_energy_j_hi: gated.1,
        energy_per_op_j: mid_energy / (issued_ops as f64),
        cycle_latency_s: (cycles as f64) / prices.hz,
        area_proxy_mm2: (shape.pes as f64) * 0.008_385,
        provenance_label: prices.label(),
        calibrated: prices.params.calibration.calibrated,
    };
    let (mode_count, linear_fit) = infer_photonic_profile(case.key, shape.pes as usize);
    let photonic_si = map_photonic_mesh(
        mode_count,
        ModulatorTech::ThermoOpticSi,
        f_sym_hz,
        issued_ops,
        linear_fit,
    )?;
    let photonic_ln = map_photonic_mesh(
        mode_count,
        ModulatorTech::ElectroOpticLiNbO3,
        f_sym_hz,
        issued_ops,
        linear_fit,
    )?;
    let cmos_reference = baseline::rows_for(case.name)?
        .into_iter()
        .next()
        .map(|row| CmosReferenceMetrics {
            workload: row.workload.to_string(),
            energy_j: row.energy,
            latency_s: row.seconds(),
            energy_per_op_j: row.energy / (issued_ops as f64),
            provenance_tag: "[S]",
        });
    let (recommended_target, recommendation_reason) =
        select_hybrid_target(&adiabatic_2lal, &photonic_si, &photonic_ln);
    Ok(HybridKernelMapping {
        kernel_key: case.key.to_string(),
        kernel_name: case.name.to_string(),
        adiabatic_2lal,
        photonic_si,
        photonic_ln,
        cmos_reference,
        recommended_target,
        recommendation_reason,
    })
}

/// Map an automatically placed R-MIR [`Mapped`] plan and [`MapTelemetry`] onto adiabatic and photonic targets.
pub fn map_rmir_hybrid(
    name: &str,
    mapped: &Mapped,
    telemetry: &MapTelemetry,
    prices: &Prices,
    f_sym_hz: f64,
    linear_reversible_fit: bool,
) -> Result<HybridKernelMapping, String> {
    if !(f_sym_hz.is_finite() && f_sym_hz > 0.0) {
        return Err("f_sym_hz must be finite and positive".into());
    }
    let run = mapped.plan.execute().map_err(|e| format!("{e:?}"))?;
    let counters = run.engine.counters();
    let shape = Shape::of(run.engine.array().config());
    let etas = prices.etas();
    let eta = etas[etas.len() / 2];
    let clocked = Ledger::of(counters, &shape, prices, eta, Mode::Clocked).total();
    let gated = Ledger::of(counters, &shape, prices, eta, Mode::Gated).total();
    let cycles = (counters.cycles + counters.backward_cycles).max(1);
    let issued_ops = total_issued_ops(counters);
    let issued_se_total = issued_se(&counters.forward) + issued_se(&counters.backward);
    let active_tiles = (mapped.lanes.len() * telemetry.sites.unwrap_or(1)).max(1) as u64;
    let wire_hops: u128 = telemetry.stages.iter().map(|s| s.wire_length).sum();
    let max_cong: u128 = telemetry
        .stages
        .iter()
        .map(|s| s.max_channel_congestion)
        .max()
        .unwrap_or(0);
    let mid_energy = 0.5 * (clocked.0 + clocked.1);
    let adiabatic_2lal = AdiabaticTileMapping {
        tile_count: active_tiles,
        mesh_wirelength_hops: wire_hops,
        max_channel_congestion: max_cong,
        issued_ops,
        issued_stage_equivalents: issued_se_total,
        cycles,
        clock_hz: prices.hz,
        tank_recovery_eta: eta,
        clocked_energy_j_lo: clocked.0,
        clocked_energy_j_hi: clocked.1,
        gated_energy_j_lo: gated.0,
        gated_energy_j_hi: gated.1,
        energy_per_op_j: mid_energy / (issued_ops as f64),
        cycle_latency_s: (cycles as f64) / prices.hz,
        area_proxy_mm2: (active_tiles as f64) * 0.008_385,
        provenance_label: prices.label(),
        calibrated: prices.params.calibration.calibrated,
    };
    let (mode_count, _) = infer_photonic_profile(name, mapped.vars + mapped.msize);
    let photonic_si = map_photonic_mesh(
        mode_count,
        ModulatorTech::ThermoOpticSi,
        f_sym_hz,
        issued_ops,
        linear_reversible_fit,
    )?;
    let photonic_ln = map_photonic_mesh(
        mode_count,
        ModulatorTech::ElectroOpticLiNbO3,
        f_sym_hz,
        issued_ops,
        linear_reversible_fit,
    )?;
    let (recommended_target, recommendation_reason) =
        select_hybrid_target(&adiabatic_2lal, &photonic_si, &photonic_ln);
    Ok(HybridKernelMapping {
        kernel_key: name.to_string(),
        kernel_name: name.to_string(),
        adiabatic_2lal,
        photonic_si,
        photonic_ln,
        cmos_reference: None,
        recommended_target,
        recommendation_reason,
    })
}

/// Map all six standard engine report kernels at the stage-2 10 MHz pick and photonic rate `f_sym_hz`.
pub fn map_all_report_cases(f_sym_hz: f64) -> Result<Vec<HybridKernelMapping>, String> {
    let tables = Tables::committed()?;
    let prices = Prices::at(&tables, 10.0e6, "stage2-10MHz")?;
    let cases = all().map_err(|e| format!("{e:?}"))?;
    let mut out = Vec::with_capacity(cases.len());
    for c in &cases {
        out.push(map_case_hybrid(c, &prices, f_sym_hz)?);
    }
    Ok(out)
}
