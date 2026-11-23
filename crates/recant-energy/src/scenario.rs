//! Calibrated orbital and 3D-stack scenario reports (#40, #2 §4.6).
//!
//! Feeds the repo's calibrated ASAP7 SPICE and Baseline A tables
//! ([`crate::calibrate::Inputs`], [`recant_sim::presets::ASAP7`]) into
//! [`recant_sim::scenario`] and renders a tagged markdown report
//! (`recant-calibrate CRATE_DIR --scenarios`). Every output is labelled
//! `UNCALIBRATED (gate open)` until the simulation gate (#23) closes, and
//! every `[I]` scenario assumption is defined once as a constant and rendered
//! directly alongside `[SIM]`, `[SIM on I]`, and `[Baseline A]` tags.

use recant_sim::delivery::Segment;
use recant_sim::presets::ASAP7;
use recant_sim::scenario::{
    FlavorVt, SeuInputs, SeuResult, Stack3dInputs, Stack3dResult, ThermalComparison, ThermalInputs,
    TidPoint, analyze_3d_stack, compare_thermal, max_tid_shift_v, parked_seu_and_scrub,
    tid_conduction_sweep,
};

use crate::calibrate::{GATE, Inputs, PICKS, Pick, corner_energy, pick};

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
    /// Orbital radiator & 1-tier thermal sensitivity:
    /// `(case_label, evidence_tag, ThermalComparison_low_step, ThermalComparison_high_step)`.
    pub orbital_thermal: Vec<(String, &'static str, ThermalComparison, ThermalComparison)>,
}

fn format_ms(seconds: f64) -> String {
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
    let p = pick(i, hz)?;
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
            let (t_lo, t_hi) = thermal_pair(e_tt, d_tt, s.eta_3d, 1.0, tiers)?;
            stack_rows.push((ic_label.clone(), s, t_lo, t_hi));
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

fn margin_at(pts: &[TidPoint], shift_v: f64) -> Result<f64, String> {
    pts.iter()
        .find(|p| (p.delta_vt_v - shift_v).abs() < 1e-12)
        .map(|p| p.conduction_margin_v)
        .ok_or_else(|| format!("missing TID shift point {shift_v}"))
}

/// Formats the full calibrated orbital & 3D-stack scenario report (#40) as markdown.
pub fn report(i: &Inputs<'_>) -> Result<String, String> {
    let base = baseline_summary(i)?;
    let baseline_area_cm2 = baseline_a_core_area_cm2()?;
    let node_ff = ASAP7.park_node_f.unwrap_or(0.0) * 1e15;
    let flux_1 = recant_sim::thermal::radiator_flux_w_per_m2(RADIATOR_EMISSIVITY, RADIATOR_TEMP_K);
    let mut s = format!(
        "# Orbital & 3D-Stack Scenario Models (#40, #2 §4.6)\n\n\
         - **Calibration**: `UNCALIBRATED ({GATE})`: calibrated ASAP7 SPICE (`data/lal2_datapath.tsv` `[SIM]`, \
         `model/bank_eta.tsv` `[SIM on I]`, #16 `V_t` sweeps `[SIM]` / SRAM `[SIM/I]`) and Baseline A \
         (`data/baseline_a.tsv` `[Baseline A]`, gated PicoRV32 at {:.0} MHz, median-energy workload `{}`: \
         {:.2} pJ/instr, {:.1} MIPS; OpenROAD core area {:.1} µm² `[Baseline A]`).\n\
         - **Stated `[I]` scenario assumptions**:\n\
           - **SEU / retention `[I]`**: parked `C_node = {:.1} fF` (#2 §4.2), `ΔV_tol = {:.2} V`, FinFET collection \
         depth `{:.2} µm`, sensitive area `{:.2} µm²`, SEC-DED `({}, {})`, fixed reference orbital fluxes \
         `{:.0e}` (LEO, scrub `{}`) and `{:.0e}` (GEO/SAA, scrub `{}`) `/cm²/s` (fixed `[I]` rates, not \
         coupled to `LET_th`), scrub cost `{:.0}×` total 2LAL ring energy/cycle, SRAM parked leak proxy \
         `{:.2} pW` (#16 `{:.2} V` buffer DC leakage extrapolated to `{:.2}`/`{:.2} V`, no committed TSV row).\n\
           - **Thermal `[I]`**: radiator `ε = {:.2}`, `T = {:.0} K` ({:.0} face: `{:.1} W/m²`), Recant single-core \
         area `{:.1}×` Baseline A core area.\n\
           - **3D delivery `[I]`**: `Q_tank = {:.0}`, `{:.0} pF/tier` phase load, `{:.0} pF` inter-tier `C_t`, \
         `{:.0} pF` package `C_t`, package path `{:.2} Ω` / `{:.1} nH`, reference phase margin `{:.1}°`.\n",
        base.clock_hz / 1e6,
        base.median_workload,
        base.median_j_per_instr * 1e12,
        base.median_ops_per_s / 1e6,
        baseline_area_cm2 * 1e8,
        node_ff,
        SEU_V_TOL_V,
        SEU_COLLECT_DEPTH_UM,
        SEU_SENSITIVE_AREA_CM2 * 1e8,
        SEU_DATA_BITS + SEU_PARITY_BITS,
        SEU_DATA_BITS,
        SEU_FLUX_LEO_PER_CM2_S,
        format_ms(SEU_SCRUB_LEO_S),
        SEU_FLUX_GEO_SAA_PER_CM2_S,
        format_ms(SEU_SCRUB_GEO_S),
        SEU_SCRUB_RING_MULT,
        SEU_SRAM_055V_LEAK_PROXY_W * 1e12,
        SEU_SRAM_PROXY_VDD_V,
        TID_REPORT_VDDS_V[0],
        TID_REPORT_VDDS_V[1],
        RADIATOR_EMISSIVITY,
        RADIATOR_TEMP_K,
        RADIATOR_FACES,
        flux_1,
        RECANT_CORE_AREA_SCALE,
        STACK_Q_TANK,
        STACK_TIER_LOAD_F * 1e12,
        STACK_INTER_TIER_CAP_F * 1e12,
        STACK_PKG_CAP_F * 1e12,
        STACK_PKG_OHM,
        STACK_PKG_H * 1e9,
        STACK_PHASE_MARGIN_DEG,
    );

    s += "\n## 1. Orbital TID `V_t`-Shift Sweep vs. `#2 §4.4` Conduction Rule (`V_dd >= 2·max|V_t|`)\n\n";
    let mut sram_two_vt = 0.0;
    let mut lvt_nom_max_mv = 0.0;
    let mut slvt_nom_max_mv = 0.0;
    let vdd_nom = TID_REPORT_VDDS_V[0];
    let [sh0, sh1, sh2] = TID_REPORT_SHIFTS_V;
    for vdd in TID_REPORT_VDDS_V {
        s += &format!("### Supply `V_dd = {vdd:.2} V`\n\n");
        s += &format!(
            "| Flavor | Tag | Base `max|V_t|` (V) | Max `Δ|V_t|` (mV) | Margin @ +{:.0} mV | Margin @ +{:.0} mV | Margin @ +{:.0} mV |\n",
            sh0 * 1e3,
            sh1 * 1e3,
            sh2 * 1e3,
        );
        s += "| --- | --- | ---: | ---: | ---: | ---: | ---: |\n";
        for (fl, max_dv, pts) in asap7_tid_sweeps(vdd)? {
            let base_vt = fl.vtn_v.max(fl.vtp_abs_v);
            let tag = if fl.name == "SRAM" {
                "[SIM/I]"
            } else {
                "[SIM]"
            };
            if (vdd - vdd_nom).abs() < 1e-9 {
                match fl.name {
                    "SRAM" => sram_two_vt = 2.0 * base_vt,
                    "LVT" => lvt_nom_max_mv = max_dv * 1e3,
                    "SLVT" => slvt_nom_max_mv = max_dv * 1e3,
                    _ => {}
                }
            }
            s += &format!(
                "| {} | {} | {:.3} | {:+.1} | {:+.1} mV | {:+.1} mV | {:+.1} mV |\n",
                fl.name,
                tag,
                base_vt,
                max_dv * 1e3,
                margin_at(&pts, sh0)? * 1e3,
                margin_at(&pts, sh1)? * 1e3,
                margin_at(&pts, sh2)? * 1e3,
            );
        }
        s += "\n";
    }
    s += &format!(
        "_Note (#16): `SRAM` already violates `V_dd >= 2|V_t|` at 0 TID (`2|V_t| = {sram_two_vt:.3} V` worst) and operates only on slow 10–100 ns ramps; TID hardening at fast ramps requires `LVT` (`{lvt_nom_max_mv:+.1} mV` at {vdd_nom:.2} V) or `SLVT` (`{slvt_nom_max_mv:+.1} mV` at {vdd_nom:.2} V)._\n"
    );

    for (idx, (hz, name, _)) in PICKS.iter().enumerate() {
        let sc = compute_pick(i, &base, *hz, name)?;
        s += &format!("\n## {}. `{name}` ({:.0} MHz)\n\n", idx + 2, hz / 1e6);

        s += "### Orbital SEU & Parked Dynamic Node vs. Static 2LAL Retention Ring\n\n";
        s += &format!(
            "_Static 2LAL ring power uses full `E_cell + (1−η)·D_hold` (`{:.2} pW/bit` `[SIM on I]`; cell-only `rf` hold is `{:.2} pW/bit` `[SIM]`), matching the thermal section's accounting._\n\n",
            sc.ring_total_w_per_bit * 1e12,
            sc.ring_cell_only_w_per_bit * 1e12,
        );
        s += "| Regime | `Q_crit` (fC) `[I]` | `LET_th` (MeV·cm²/mg) `[I]` | Upsets/bit/day `[I]` | Double-bit P/word/scrub `[I]` | Parked+ECC (pW/bit) `[I]` | Static 2LAL Ring (pW/bit) `[SIM on I]` | Parked / Static `[SIM on I]` |\n";
        s += "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n";
        for (label, r) in &sc.seu_cases {
            s += &format!(
                "| {} | {:.2} | {:.3} | {:.2e} | {:.2e} | {:.2} | {:.2} | {:.3}× |\n",
                label,
                r.q_crit_c * 1e15,
                r.let_threshold_mev_cm2_per_mg,
                r.upsets_per_bit_day,
                r.double_bit_fail_prob_per_word_scrub,
                r.parked_ecc_w_per_bit * 1e12,
                r.static_ring_w_per_bit * 1e12,
                r.parked_to_static_power_ratio,
            );
        }

        s += &format!(
            "\n### Orbital Compute per Radiator Area (`{RADIATOR_TEMP_K:.0} K`, `ε = {RADIATOR_EMISSIVITY:.2}`, {RADIATOR_FACES:.0} face) vs. Baseline A (`{}`)\n\n",
            base.median_workload
        );
        s += "| Scenario | Tag | CMOS (TOPS/m²) `[Baseline A]` | Recant (TOPS/m²) | Radiator Gain (`M`) | Iso-Throughput Cores `[I]` | Silicon Area Ratio `[I]` |\n";
        s += "| --- | --- | ---: | ---: | ---: | ---: | ---: |\n";
        for (label, tag, lo, hi) in &sc.orbital_thermal {
            s += &format!(
                "| {} | {} | {:.1} | {:.1}–{:.1} | {:.2}–{:.2}× | {:.1} | {:.1}× |\n",
                label,
                tag,
                lo.cmos_ops_per_s_per_m2 / 1e12,
                hi.recant_ops_per_s_per_m2 / 1e12,
                lo.recant_ops_per_s_per_m2 / 1e12,
                hi.energy_multiplier_m,
                lo.energy_multiplier_m,
                lo.recant_cores_for_iso_throughput,
                lo.iso_throughput_area_ratio,
            );
        }

        s += "\n### 3D-Stack Tier-to-Tier Power-Clock Delivery & Power Density (`W/cm²`, `[SIM on I]` + `[I]`)\n\n";
        s += &format!(
            "| Interconnect | Tiers | Loaded `Q` `[I]` | `η_3d` `[SIM on I]` | Top-Tier Gain `[I]` | Max Skew (°) `[I]` | Within {STACK_PHASE_MARGIN_DEG:.1}°? | CMOS Stack (W/cm²) `[Baseline A]` | Recant / Tier (W/cm²) `[SIM on I]` | Recant Stack (W/cm²) `[SIM on I]` |\n"
        );
        s += "| --- | ---: | ---: | ---: | ---: | ---: | --- | ---: | ---: | ---: |\n";
        for (ic, st, lo, hi) in &sc.stack_rows {
            let top_gain = st.per_tier.last().map_or(1.0, |t| t.voltage_gain);
            s += &format!(
                "| {} | {} | {:.1} | {:.4} | {:.5} | {:.4} | {} | {:.1} | {:.3}–{:.3} | {:.3}–{:.3} |\n",
                ic,
                st.tiers,
                st.stack_loaded_q,
                st.eta_3d,
                top_gain,
                st.max_tier_skew_deg,
                if st.skew_within_margin { "yes" } else { "NO" },
                lo.cmos_stack_w_per_cm2,
                lo.recant_w_per_cm2_per_tier,
                hi.recant_w_per_cm2_per_tier,
                lo.recant_stack_w_per_cm2,
                hi.recant_stack_w_per_cm2,
            );
        }
        s += &format!(
            "\n_Note: `η_3d` clamps added delivery loss at `>= 0` (never exceeding 1-tier `base_eta`); on low-tier hybrid-bond rows, amortizing the shared `{:.0} pF` package capacitance across `N` tiers offsets small vertical loss while loaded `Q` still declines as shown._\n",
            STACK_PKG_CAP_F * 1e12,
        );
    }

    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measured::Table;

    fn repo_inputs() -> (Table, Table, Table) {
        let dp = Table::parse(crate::DATAPATH_TSV, "unit").expect("datapath tsv");
        let base = Table::parse(crate::BASELINE_A_TSV, "workload").expect("baseline tsv");
        let bank_text = include_str!("../model/bank_eta.tsv");
        let bank = Table::parse(bank_text, "kind").expect("bank tsv");
        (dp, base, bank)
    }

    #[test]
    fn calibrated_scenarios_pin_ss125_3d_tid_and_seu_values() {
        let (dp, base, bank) = repo_inputs();
        let inp = Inputs {
            datapath: &dp,
            baseline: &base,
            bank: &bank,
            assumed: crate::ASSUMED,
        };
        let b = baseline_summary(&inp).expect("baseline summary");
        assert!((b.clock_hz - 500e6).abs() < 1.0);
        assert_eq!(b.median_workload, "ekf_q16");
        assert!((b.median_j_per_instr * 1e12 - 19.22).abs() < 0.05);

        let md = report(&inp).expect("scenario report");
        assert!(md.contains("UNCALIBRATED (gate-open)"));
        assert!(md.contains("[SIM on I]"));
        assert!(md.contains("[Baseline A]"));
        assert!(md.contains("## 2. `stage2-10MHz`"));
        assert!(md.contains("## 3. `stage2-1MHz`"));

        // Pin SS 125 C end-matched E_cell & D ranges (not swapped hot factor).
        let sc10 = compute_pick(&inp, &b, 10e6, "stage2-10MHz").expect("10 MHz");
        let (_, _, lo10, hi10) = &sc10.orbital_thermal[2];
        assert!(
            (hi10.energy_multiplier_m - 11.29).abs() < 0.15
                && (lo10.energy_multiplier_m - 21.26).abs() < 0.25,
            "10 MHz SS 125 C M: {:.2}..{:.2}",
            hi10.energy_multiplier_m,
            lo10.energy_multiplier_m
        );
        let sc1 = compute_pick(&inp, &b, 1e6, "stage2-1MHz").expect("1 MHz");
        let (_, _, lo1, hi1) = &sc1.orbital_thermal[2];
        assert!(
            (hi1.energy_multiplier_m - 2.47).abs() < 0.10
                && (lo1.energy_multiplier_m - 4.51).abs() < 0.10,
            "1 MHz SS 125 C M: {:.2}..{:.2}",
            hi1.energy_multiplier_m,
            lo1.energy_multiplier_m
        );

        // Pin full static ring power > cell-only hold power.
        assert!(sc10.ring_total_w_per_bit > 3.0 * sc10.ring_cell_only_w_per_bit);
        assert!((sc10.seu_cases[0].1.let_threshold_mev_cm2_per_mg - 0.386).abs() < 0.002);

        // Pin 10 MHz TSV 8-tier skew, gain, and eta_3d.
        let tsv8 = &sc10.stack_rows[7].1;
        assert_eq!(tsv8.tiers, 8);
        assert!((tsv8.max_tier_skew_deg - 0.2016).abs() < 0.002);
        assert!(
            (tsv8.eta_3d - 0.9820).abs() < 0.0005,
            "eta_3d {}",
            tsv8.eta_3d
        );
        assert!(tsv8.per_tier[7].voltage_gain > 0.99);

        // Baseline A 4-tier CMOS stack exceeds 100 W/cm^2 thermal ceiling.
        let cmos_4t = sc10.stack_rows[2].2.cmos_stack_w_per_cm2;
        assert!(
            cmos_4t > 100.0,
            "expected 4T CMOS > 100 W/cm^2, got {cmos_4t}"
        );
    }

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
