//! Markdown renderer for the calibrated orbital and 3D-stack scenario
//! report (#40, #2 §4.6).
//!
//! Renders the structured outputs computed by [`crate::scenario`] into the
//! tagged markdown report printed by `recant-calibrate CRATE_DIR --scenarios`.
//! Each pick's section carries its set's gate state
//! ([`crate::calibrate::gate_closed`]): `CALIBRATED (gate-closed)` at
//! 10 MHz, `UNCALIBRATED (gate-open)` at 1 MHz; the TID sweep, which no
//! criterion of the gate covers, is `UNCALIBRATED`. Every `[I]` scenario
//! assumption is rendered from its single constant in [`crate::scenario`]
//! alongside `[SIM]`, `[SIM on I]`, and `[Baseline A]` tags, calibrated
//! pick or not.

use recant_sim::presets::ASAP7;
use recant_sim::scenario::TidPoint;

use crate::calibrate::{Inputs, PICKS, TYPICAL, gate_closed};
use crate::scenario::{
    RADIATOR_EMISSIVITY, RADIATOR_FACES, RADIATOR_TEMP_K, RECANT_CORE_AREA_SCALE,
    SEU_COLLECT_DEPTH_UM, SEU_DATA_BITS, SEU_FLUX_GEO_SAA_PER_CM2_S, SEU_FLUX_LEO_PER_CM2_S,
    SEU_PARITY_BITS, SEU_SCRUB_GEO_S, SEU_SCRUB_LEO_S, SEU_SCRUB_RING_MULT, SEU_SENSITIVE_AREA_CM2,
    SEU_SRAM_055V_LEAK_PROXY_W, SEU_SRAM_PROXY_VDD_V, SEU_V_TOL_V, STACK_INTER_TIER_CAP_F,
    STACK_PHASE_MARGIN_DEG, STACK_PKG_CAP_F, STACK_PKG_H, STACK_PKG_OHM, STACK_Q_TANK,
    STACK_TIER_LOAD_F, TID_REPORT_SHIFTS_V, TID_REPORT_VDDS_V, asap7_tid_sweeps,
    baseline_a_core_area_cm2, baseline_summary, compute_pick, format_ms,
};

/// The label of the figures at pick `hz`.
fn word(hz: f64) -> &'static str {
    match gate_closed(hz, TYPICAL) {
        true => "CALIBRATED (gate-closed)",
        false => "UNCALIBRATED (gate-open)",
    }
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
         - **Calibration**, per pick (each section states its own): `stage2-10MHz` `{}`, `stage2-1MHz` `{}`; \
         §1's TID sweep is `UNCALIBRATED` (no gate criterion covers it); every `[I]` below stays `[I]` at both picks. \
         The inputs: calibrated ASAP7 SPICE (`data/lal2_datapath.tsv` `[SIM]`, \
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
        word(10e6),
        word(1e6),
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
        s += &format!(
            "\n## {}. `{name}` ({:.0} MHz)\n\n_Calibration: `{}`._\n\n",
            idx + 2,
            hz / 1e6,
            word(*hz)
        );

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
        for (idx, (ic, st, lo, hi)) in sc.stack_rows.iter().enumerate() {
            let top_gain = st.per_tier.last().map_or(1.0, |t| t.voltage_gain);
            let eta_hi_3d = sc.stack_eta_3d[idx].1;
            s += &format!(
                "| {} | {} | {:.1} | {:.4} | {:.5} | {:.4} | {} | {:.1} | {:.3}–{:.3} | {:.3}–{:.3} |\n",
                ic,
                st.tiers,
                st.stack_loaded_q,
                eta_hi_3d,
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
