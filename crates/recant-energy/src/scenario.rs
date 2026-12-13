//! Calibrated orbital and 3D-stack scenario models (#40, #2 §4.6).
//!
//! Feeds the repo's calibrated ASAP7 SPICE and Baseline A tables
//! ([`crate::calibrate::Inputs`], [`recant_sim::presets::ASAP7`]) into
//! [`recant_sim::scenario`] and [`recant_sim::stack_3d`] and produces structured
//! scenario outputs for [`crate::scenario_report::report`]. Every `[I]` scenario
//! assumption is defined once as a constant here so computation and markdown
//! reporting share the same inputs.

use recant_sim::delivery::Segment;
use recant_sim::presets::ASAP7;
use recant_sim::scenario::{
    FlavorVt, SeuInputs, SeuResult, ThermalComparison, ThermalInputs, TidPoint, compare_thermal,
    max_tid_shift_v, parked_seu_and_scrub, tid_conduction_sweep,
};
use recant_sim::stack_3d::{Stack3dInputs, Stack3dResult, analyze_3d_stack};

use crate::calibrate::{Inputs, Pick, TYPICAL, corner_energy, pick};

/// Authoritative Baseline A PicoRV32 OpenROAD ASAP7 place-and-route log (#22).
const BASELINE_A_PNR_LOG: &str = include_str!("../../recant-baseline/tests/data/pnr.log");

/// Parses the OpenROAD `[INFO IFP-0102] Core area: <N> um^2` line and returns
/// the core area in cm² (`1 µm² = 1e-8 cm²`).
pub fn parse_pnr_core_area_cm2(log: &str) -> Result<f64, String> {
    let mut found: Option<f64> = None;
    for line in log.lines() {
        let Some(rest) = line.strip_prefix("[INFO IFP-0102] Core area:") else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let num_str = parts
            .next()
            .ok_or_else(|| format!("missing core area value in `{line}`"))?;
        let unit = parts
            .next()
            .ok_or_else(|| format!("missing core area unit in `{line}`"))?;
        if unit != "um^2" || parts.next().is_some() {
            return Err(format!("expected `<area> um^2` in `{line}`"));
        }
        let area_um2: f64 = num_str
            .parse()
            .map_err(|e| format!("invalid core area `{num_str}` in `{line}`: {e}"))?;
        if !area_um2.is_finite() || area_um2 <= 0.0 {
            return Err(format!("non-positive core area {area_um2} in `{line}`"));
        }
        if found.is_some() {
            return Err("multiple `[INFO IFP-0102] Core area:` lines in pnr.log".into());
        }
        found = Some(area_um2 * 1e-8);
    }
    found.ok_or_else(|| "missing `[INFO IFP-0102] Core area:` line in pnr.log".into())
}

/// Baseline A PicoRV32 OpenROAD ASAP7 core area in cm², parsed directly from
/// `crates/recant-baseline/tests/data/pnr.log` (`[Baseline A]`).
pub fn baseline_a_core_area_cm2() -> Result<f64, String> {
    parse_pnr_core_area_cm2(BASELINE_A_PNR_LOG)
}

/// Assumed Recant-Core single-core area multiplier over Baseline A PicoRV32 `[I]`.
pub const RECANT_CORE_AREA_SCALE: f64 = 2.5;

/// Parked node voltage upset tolerance, V `[I]`.
pub const SEU_V_TOL_V: f64 = 0.20;
/// Sensitive silicon collection depth, µm `[I]`.
pub const SEU_COLLECT_DEPTH_UM: f64 = 0.05;
/// Sensitive bit cross-section, cm² `[I]`.
pub const SEU_SENSITIVE_AREA_CM2: f64 = 1.0e-10;
/// Logical data bits per ECC word `[I]`.
pub const SEU_DATA_BITS: u32 = 64;
/// ECC parity bits per word (SEC-DED) `[I]`.
pub const SEU_PARITY_BITS: u32 = 8;
/// Reference LEO particle flux, particles/(cm²·s) `[I]`.
pub const SEU_FLUX_LEO_PER_CM2_S: f64 = 1.0e-2;
/// Reference GEO/SAA particle flux, particles/(cm²·s) `[I]`.
pub const SEU_FLUX_GEO_SAA_PER_CM2_S: f64 = 1.0;
/// LEO scrub interval, seconds `[I]`.
pub const SEU_SCRUB_LEO_S: f64 = 0.1;
/// GEO/SAA scrub interval, seconds `[I]`.
pub const SEU_SCRUB_GEO_S: f64 = 1.0e-3;
/// Scrub operation cost in multiples of total 2LAL ring energy/cycle `[I]`.
pub const SEU_SCRUB_RING_MULT: f64 = 4.0;
/// Supply voltage of the `#16` SRAM buffer DC leakage proxy measurement, V `[I]`.
pub const SEU_SRAM_PROXY_VDD_V: f64 = 0.55;
/// `#16` SRAM `0.55 V` buffer DC leakage (`2.97 pW`), extrapolated as `[I]`
/// proxy to `0.70 V` / `0.60 V` (no committed TSV row at `0.70`/`0.60 V`).
pub const SEU_SRAM_055V_LEAK_PROXY_W: f64 = 2.97e-12;

/// Orbital radiator emissivity `[I]`.
pub const RADIATOR_EMISSIVITY: f64 = 0.90;
/// Orbital radiator rejecting temperature, K `[I]`.
pub const RADIATOR_TEMP_K: f64 = 300.0;
/// Orbital radiator faces (`1.0` single-sided) `[I]`.
pub const RADIATOR_FACES: f64 = 1.0;

/// Step overhead multiplier for Tier A kernel-scale orbital sensitivity `[I]`.
pub const ORBITAL_OVERHEAD_TIER_A: f64 = 2.0;
/// Step overhead multiplier for spill-bound kernel orbital sensitivity `[I]`.
pub const ORBITAL_OVERHEAD_SPILL: f64 = 10.0;

/// Unloaded in-package tank inductor quality factor `[I]`.
pub const STACK_Q_TANK: f64 = 200.0;
/// Per-tier rail capacitance, single-sourced from [`crate::calibrate::BANK_C_REF_F`]
/// (also re-exported as `recant_spice::bank::C_REF`), F `[I]`.
pub use crate::calibrate::BANK_C_REF_F as STACK_TIER_LOAD_F;
/// Inter-tier parasitic capacitance added to `C_tank` per boundary, F `[I]`.
pub const STACK_INTER_TIER_CAP_F: f64 = 2.0e-12;
/// Package capacitance on the tank node, F `[I]`.
pub const STACK_PKG_CAP_F: f64 = 5.0e-12;
/// Package series resistance to tier 1, Ω `[I]`.
pub const STACK_PKG_OHM: f64 = 0.05;
/// Package series inductance to tier 1, H `[I]`.
pub const STACK_PKG_H: f64 = 0.5e-9;
/// Reference harmonic phase margin for tier-to-tier skew, degrees.
pub const STACK_PHASE_MARGIN_DEG: f64 = 2.0;
/// Hybrid-bond inter-tier vertical power-clock segment `[I]`.
pub const STACK_HYBRID_BONDS: Segment = Segment {
    ohm: 0.5,
    henry: 10.0e-12,
    parallel: 100,
};
/// TSV-array inter-tier vertical power-clock segment `[I]`.
pub const STACK_TSV_ARRAY: Segment = Segment {
    ohm: 2.0,
    henry: 50.0e-12,
    parallel: 20,
};

/// Supply voltages rendered in the TID sweep tables, V.
pub const TID_REPORT_VDDS_V: [f64; 2] = [0.70, 0.60];
/// Shift columns rendered in the TID sweep tables, V (subset of [`TID_SHIFTS_V`]).
pub const TID_REPORT_SHIFTS_V: [f64; 3] = [0.0, 0.050, 0.100];

/// Worst-case ASAP7 device thresholds from `#16` SPICE sweeps:
/// `SLVT`, `LVT`, `RVT` (`SS −40 °C` `[SIM]`); `SRAM` (`2·max|V_t| = 0.834 V`
/// worst in `#16`, half-value `0.417 V` `[SIM/I]` — separate `V_tn`/`|V_tp|`
/// and corner not tabulated in `#16`).
pub const ASAP7_FLAVORS: [FlavorVt; 4] = [
    FlavorVt {
        name: "SLVT",
        vtn_v: 0.190,
        vtp_abs_v: 0.212,
    },
    FlavorVt {
        name: "LVT",
        vtn_v: 0.252,
        vtp_abs_v: 0.273,
    },
    FlavorVt {
        name: "RVT",
        vtn_v: 0.320,
        vtp_abs_v: 0.334,
    },
    FlavorVt {
        name: "SRAM",
        vtn_v: 0.417,
        vtp_abs_v: 0.417,
    },
];

/// TID threshold-shift sweep points (V) evaluated against `V_dd >= 2·max|V_t|`.
pub const TID_SHIFTS_V: [f64; 6] = [0.0, 0.025, 0.050, 0.075, 0.100, 0.150];

/// Standard 3D stack tier counts evaluated for power-clock delivery and thermal density.
pub const STACK_TIERS: [u32; 4] = [1, 2, 4, 8];

/// Baseline A representative workload selected at the median `pj_per_instr` of
/// `data/baseline_a.tsv` so energy and throughput come from one consistent row.
#[derive(Debug, Clone, PartialEq)]
pub struct BaselineSummary {
    /// Clock frequency, Hz (`500 MHz`).
    pub clock_hz: f64,
    /// Name of the workload sitting at the median `pj_per_instr`.
    pub median_workload: String,
    /// Energy per retired RV32IM instruction of `median_workload`, J.
    pub median_j_per_instr: f64,
    /// Retired throughput (`clock_hz * retired / cycles`) of `median_workload`, ops/s.
    pub median_ops_per_s: f64,
}

/// Extracts the median-energy workload row from `data/baseline_a.tsv`.
pub fn baseline_summary(i: &Inputs<'_>) -> Result<BaselineSummary, String> {
    let rows = i.baseline.select(&[])?;
    if rows.is_empty() {
        return Err("baseline_a.tsv has no workload rows".into());
    }
    let clock_hz = i.baseline.named_num("clock_hz")?;
    let mut items = Vec::with_capacity(rows.len());
    for r in &rows {
        let name = r.cell("workload")?.to_string();
        let e = r.num("energy_nj")? * 1e-9;
        let cyc = r.num("cycles")?;
        let ret = r.num("retired")?;
        items.push((e / ret, clock_hz * ret / cyc, name));
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (j, ops, name) = items[items.len() / 2].clone();
    Ok(BaselineSummary {
        clock_hz,
        median_workload: name,
        median_j_per_instr: j,
        median_ops_per_s: ops,
    })
}

/// Complete structured outputs of the calibrated orbital & 3D-stack scenario
/// model (#40), computed for one clock pick (`stage2-10MHz` or `stage2-1MHz`).
#[derive(Debug, Clone)]
pub struct PickScenarios {
    /// Parameter set label (e.g. `"stage2-10MHz"`).
    pub name: &'static str,
    /// Calibrated pick parameters.
    pub pick: Pick,
    /// Cell-only 2LAL `rf` hold power (`own_j * hz`), W/bit `[SIM]`.
    pub ring_cell_only_w_per_bit: f64,
    /// Total 2LAL `rf` hold power including `(1 − η_hi)·r_hi·D_hold`, W/bit `[SIM on I]`.
    pub ring_total_w_per_bit: f64,
    /// Orbital SEU + ECC/scrub comparisons: `(case_label, SeuResult)`.
    pub seu_cases: Vec<(String, SeuResult)>,
    /// 3D stack delivery + thermal rows:
    /// `(interconnect_label, Stack3dResult, ThermalComparison_low_step, ThermalComparison_high_step)`.
    pub stack_rows: Vec<(String, Stack3dResult, ThermalComparison, ThermalComparison)>,
    /// Derated 3D ledger efficiencies `(eta_lo, eta_hi)` for each entry of [`Self::stack_rows`],
    /// converted from `C_L·V²` delivery loss to the pick's `C_T·V²` basis (`r.0` and `r.1`).
    pub stack_eta_3d: Vec<(f64, f64)>,
    /// Orbital radiator & 1-tier thermal sensitivity:
    /// `(case_label, evidence_tag, ThermalComparison_low_step, ThermalComparison_high_step)`.
    pub orbital_thermal: Vec<(String, &'static str, ThermalComparison, ThermalComparison)>,
}

pub(crate) fn format_ms(seconds: f64) -> String {
    let ms = seconds * 1e3;
    if (ms - ms.round()).abs() < 1e-6 {
        format!("{:.0} ms", ms.round())
    } else {
        format!("{ms:.2} ms")
    }
}

fn format_seu_label(regime: &str, leak_desc: &str, vdd_v: f64, scrub_s: f64) -> String {
    format!(
        "{regime} ({leak_desc} {vdd_v:.2} V, {} scrub)",
        format_ms(scrub_s)
    )
}

fn format_interconnect_label(kind: &str, hop: Segment) -> String {
    format!(
        "{kind} ({}x {:.1} ohm, {:.0} pH)",
        hop.parallel,
        hop.ohm,
        hop.henry * 1e12
    )
}

/// Computes the calibrated orbital & 3D-stack scenarios for one pick (`hz`).
pub fn compute_pick(
    i: &Inputs<'_>,
    base: &BaselineSummary,
    hz: f64,
    name: &'static str,
) -> Result<PickScenarios, String> {
    let p = pick(i, hz, TYPICAL)?;
    let (tt_corner, tt_temp) = ("TT", "25");
    let (ss_corner, ss_temp) = ("SS", "125");
    let (e_tt, d_tt, (rf_own_tt, rf_dlv_tt)) = corner_energy(i, hz, (tt_corner, tt_temp))?;
    let (e_ss125, d_ss125, _) = corner_energy(i, hz, (ss_corner, ss_temp))?;
    let baseline_area_cm2 = baseline_a_core_area_cm2()?;
    let node_f = ASAP7
        .park_node_f
        .ok_or_else(|| "ASAP7 preset lacks park_node_f".to_string())?;
    let leak_a = ASAP7
        .inverter_off_a
        .ok_or_else(|| "ASAP7 preset lacks inverter_off_a".to_string())?;
    let lvt_leak_w = leak_a * ASAP7.vdd_nominal_v;
    let eta_hi = p.eta[2];
    let eta_lo = p.eta[0];

    // Full ring accounting matching thermal section: E_cell + (1 - eta_hi) * r_hi * D_hold.
    let ring_total_j = rf_own_tt + (1.0 - eta_hi) * p.r.1 * rf_dlv_tt;
    let scrub_op_j = SEU_SCRUB_RING_MULT * ring_total_j;

    let seu_specs = [
        (
            format_seu_label(
                "LEO",
                "SRAM leak proxy [I] @",
                SEU_SRAM_PROXY_VDD_V,
                SEU_SCRUB_LEO_S,
            ),
            SEU_FLUX_LEO_PER_CM2_S,
            SEU_SCRUB_LEO_S,
            SEU_SRAM_055V_LEAK_PROXY_W,
        ),
        (
            format_seu_label(
                "GEO/SAA",
                "SRAM leak proxy [I] @",
                SEU_SRAM_PROXY_VDD_V,
                SEU_SCRUB_GEO_S,
            ),
            SEU_FLUX_GEO_SAA_PER_CM2_S,
            SEU_SCRUB_GEO_S,
            SEU_SRAM_055V_LEAK_PROXY_W,
        ),
        (
            format_seu_label(
                "GEO/SAA",
                "LVT Liberty leak [SIM] @",
                ASAP7.vdd_nominal_v,
                SEU_SCRUB_GEO_S,
            ),
            SEU_FLUX_GEO_SAA_PER_CM2_S,
            SEU_SCRUB_GEO_S,
            lvt_leak_w,
        ),
    ];
    let mut seu_cases = Vec::with_capacity(seu_specs.len());
    for (label, flux, t_scrub, leak_w) in seu_specs {
        let res = parked_seu_and_scrub(&SeuInputs {
            node_f,
            v_tol_v: SEU_V_TOL_V,
            collect_depth_um: SEU_COLLECT_DEPTH_UM,
            flux_above_let_per_cm2_s: flux,
            sensitive_area_cm2: SEU_SENSITIVE_AREA_CM2,
            data_bits_per_word: SEU_DATA_BITS,
            parity_bits_per_word: SEU_PARITY_BITS,
            scrub_interval_s: t_scrub,
            clock_hz: p.hz,
            park_leak_w_per_bit: leak_w,
            scrub_op_j_per_bit: scrub_op_j,
            static_ring_j_per_bit_cycle: ring_total_j,
        })
        .map_err(|e| format!("{name} SEU {label}: {e}"))?;
        seu_cases.push((label, res));
    }

    let pkg_path = [Segment {
        ohm: STACK_PKG_OHM,
        henry: STACK_PKG_H,
        parallel: 1,
    }];
    let interconnects = [
        (
            format_interconnect_label("Hybrid bonds", STACK_HYBRID_BONDS),
            STACK_HYBRID_BONDS,
        ),
        (
            format_interconnect_label("TSV array", STACK_TSV_ARRAY),
            STACK_TSV_ARRAY,
        ),
    ];
    let recant_area = baseline_area_cm2 * RECANT_CORE_AREA_SCALE;
    let step_j = |e_cell: f64, d: f64, eta: f64| e_cell + (1.0 - eta) * d;
    let thermal_pair = |e_pair: (f64, f64),
                        d_pair: (f64, f64),
                        eta: f64,
                        steps_per_op: f64,
                        tiers: u32|
     -> Result<(ThermalComparison, ThermalComparison), String> {
        let make = |e_step: f64| {
            compare_thermal(&ThermalInputs {
                cmos_j_per_op: base.median_j_per_instr,
                cmos_ops_per_s: base.median_ops_per_s,
                cmos_core_area_cm2: baseline_area_cm2,
                recant_j_per_cmos_op: e_step * steps_per_op,
                recant_steps_per_cmos_op: steps_per_op,
                recant_clock_hz: p.hz,
                recant_core_area_cm2: recant_area,
                tiers,
                radiator_emissivity: RADIATOR_EMISSIVITY,
                radiator_temp_k: RADIATOR_TEMP_K,
                radiator_faces: RADIATOR_FACES,
            })
            .map_err(|e| format!("{name} thermal: {e}"))
        };
        Ok((
            make(step_j(e_pair.0, d_pair.0, eta))?,
            make(step_j(e_pair.1, d_pair.1, eta))?,
        ))
    };

    let mut stack_rows = Vec::new();
    let mut stack_eta_3d = Vec::new();
    for (ic_label, hop) in &interconnects {
        for tiers in STACK_TIERS {
            let s = analyze_3d_stack(&Stack3dInputs {
                tiers,
                frequency_hz: p.hz,
                q_tank: STACK_Q_TANK,
                base_eta: eta_hi,
                tier_load_f: STACK_TIER_LOAD_F,
                inter_tier_cap_f: STACK_INTER_TIER_CAP_F,
                package_cap_f: STACK_PKG_CAP_F,
                package_path: &pkg_path,
                vertical_hop: *hop,
                phase_margin_deg: STACK_PHASE_MARGIN_DEG,
            })
            .map_err(|e| format!("{name} 3D {ic_label} {tiers}T: {e}"))?;
            let eta_lo_3d = s
                .eta_3d_for_ct_per_delivered(eta_hi, p.r.0)
                .map_err(|e| format!("{name} 3D {ic_label} {tiers}T lo: {e}"))?;
            let eta_hi_3d = s
                .eta_3d_for_ct_per_delivered(eta_hi, p.r.1)
                .map_err(|e| format!("{name} 3D {ic_label} {tiers}T hi: {e}"))?;
            let (t_lo, _) = thermal_pair(e_tt, d_tt, eta_lo_3d, 1.0, tiers)?;
            let (_, t_hi) = thermal_pair(e_tt, d_tt, eta_hi_3d, 1.0, tiers)?;
            stack_rows.push((ic_label.clone(), s, t_lo, t_hi));
            stack_eta_3d.push((eta_lo_3d, eta_hi_3d));
        }
    }

    let cases = [
        (
            format!("{tt_corner} {tt_temp} C, 1:1 step (high eta)"),
            "[SIM on I]",
            e_tt,
            d_tt,
            eta_hi,
            1.0,
        ),
        (
            format!("{tt_corner} {tt_temp} C, 1:1 step (low eta)"),
            "[SIM on I]",
            e_tt,
            d_tt,
            eta_lo,
            1.0,
        ),
        (
            format!(
                "{ss_corner} {ss_temp} C E_cell & D [SIM], {tt_corner} bank eta [SIM on I], 1:1 step"
            ),
            "[SIM on I]",
            e_ss125,
            d_ss125,
            eta_hi,
            1.0,
        ),
        (
            format!(
                "{tt_corner} {tt_temp} C, {ORBITAL_OVERHEAD_TIER_A:.0}x step overhead (Tier A kernel scale)"
            ),
            "[SIM on I] + [I]",
            e_tt,
            d_tt,
            eta_hi,
            ORBITAL_OVERHEAD_TIER_A,
        ),
        (
            format!(
                "{tt_corner} {tt_temp} C, {ORBITAL_OVERHEAD_SPILL:.0}x step overhead (spill-bound kernel)"
            ),
            "[SIM on I] + [I]",
            e_tt,
            d_tt,
            eta_hi,
            ORBITAL_OVERHEAD_SPILL,
        ),
    ];
    let mut orbital_thermal = Vec::with_capacity(cases.len());
    for (label, tag, e_pair, d_pair, eta, ratio) in cases {
        let (t_lo, t_hi) = thermal_pair(e_pair, d_pair, eta, ratio, 1)?;
        orbital_thermal.push((label, tag, t_lo, t_hi));
    }

    Ok(PickScenarios {
        name,
        pick: p,
        ring_cell_only_w_per_bit: rf_own_tt * hz,
        ring_total_w_per_bit: ring_total_j * hz,
        seu_cases,
        stack_rows,
        stack_eta_3d,
        orbital_thermal,
    })
}

/// Runs the TID `V_t`-shift sweep across all four calibrated ASAP7 flavors.
pub fn asap7_tid_sweeps(vdd_v: f64) -> Result<Vec<(FlavorVt, f64, Vec<TidPoint>)>, String> {
    let mut out = Vec::with_capacity(ASAP7_FLAVORS.len());
    for fl in ASAP7_FLAVORS {
        let pts = tid_conduction_sweep(fl, vdd_v, &TID_SHIFTS_V)
            .map_err(|e| format!("TID sweep {}: {e}", fl.name))?;
        let max_dv = max_tid_shift_v(fl, vdd_v).map_err(|e| format!("TID max {}: {e}", fl.name))?;
        out.push((fl, max_dv, pts));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pnr_core_area_parser_and_formatted_labels_track_inputs() {
        let area = baseline_a_core_area_cm2().expect("committed pnr.log area");
        assert!((area - 3_354.129e-8).abs() < 1e-15);
        assert!(parse_pnr_core_area_cm2("no area line here").is_err());
        assert!(parse_pnr_core_area_cm2("[INFO IFP-0102] Core area: 0 um^2").is_err());
        assert!(parse_pnr_core_area_cm2("[INFO IFP-0102] Core area: 100 mm^2").is_err());
        assert!(
            parse_pnr_core_area_cm2(
                "[INFO IFP-0102] Core area: 100 um^2\n[INFO IFP-0102] Core area: 200 um^2"
            )
            .is_err()
        );
        assert_eq!(
            format_seu_label("LEO", "SRAM leak proxy [I] @", 0.65, 0.25),
            "LEO (SRAM leak proxy [I] @ 0.65 V, 250 ms scrub)"
        );
        assert_eq!(
            format_seu_label("GEO/SAA", "SRAM leak proxy [I] @", 0.55, 5e-4),
            "GEO/SAA (SRAM leak proxy [I] @ 0.55 V, 0.50 ms scrub)"
        );
        assert_eq!(
            format_interconnect_label(
                "Hybrid bonds",
                Segment {
                    ohm: 0.7,
                    henry: 15.0e-12,
                    parallel: 64
                }
            ),
            "Hybrid bonds (64x 0.7 ohm, 15 pH)"
        );
        assert_eq!(STACK_TIER_LOAD_F, crate::calibrate::BANK_C_REF_F);
    }
}
