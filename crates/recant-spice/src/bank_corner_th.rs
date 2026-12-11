//! Issue #1826 (Refs #586) Part 1: Real ASAP7 BSIM-CMG antipodal track/hold
//! (T/H) front-end specifications, transient deck generator (`nmos_sram` +
//! `pmos_sram` transmission gate with `rc`/`rg`, plus dummy half-size switch
//! and leaky `Flavor::Slvt` mutant branches on `1 MHz FF 125 °C`), portable
//! store keys, analytical `kT/C` noise, and `bank_slow_cost` `Δη_frontend`.

use std::fmt::Write as _;

use crate::bank::{C_REF, Cx, Design};
use crate::bank_card_key as bck;
use crate::bank_corner_even_policy::scale_phasors;
use crate::bank_corner_even_signoff_pins::pinned_worst_even_cx;
use crate::bank_corner_relock::{CornerTau, LOOP, design_for_tau};
use crate::bank_cosim_wire as wire;
use crate::bank_even::EVENS;
use crate::bank_slow::{SLOW, Slow, StrobeMode};
use crate::bank_slow_cost::{COST, Cost, FrontEndCost};
use crate::bank_trap_cap::CONTACT_OHM_FIN;
use crate::bank_trap_corners::portable_spec;
use crate::bank_trap_feol::GATE_OHM_FIN;
use crate::deck::Tools;
use crate::devices::Pair;
use crate::vdd_flavor::Cond;

/// Boltzmann's constant, J/K.
pub const KB_J_PER_K: f64 = 1.380_649e-23;

/// Swept hold capacitances, fF.
pub const TH_CAPS_FF: [f64; 4] = [10.0, 25.0, 50.0, 100.0];

/// Selected minimax hold-capacitance index (`C_h* = 25 fF`, minimizing worst
/// `TT max_share` across the `4` `1 MHz` derated corners while keeping
/// `σ_kTC_diff <= 0.332 mV < 0.50 mV` and `E_th <= 21.55 fJ`).
pub const CH_STAR_IDX: usize = 1;

/// Selected minimax hold capacitance `C_h*`, fF (`25.0 fF`).
pub const CH_STAR_FF: f64 = TH_CAPS_FF[CH_STAR_IDX];

/// Main CMOS transmission-gate fin count (`2` NMOS + `2` PMOS fins, minimal even
/// FinFET sizing admitting an exact integer `1`-fin half-size dummy switch).
pub const TH_NFIN: u32 = 2;

/// Half-size dummy charge-injection cancellation switch fin count (`TH_NFIN / 2`).
pub const TH_DUMMY_NFIN: u32 = TH_NFIN / 2;

/// Complementary strobe clock rise/fall edge time, s (`25 ps` PWL drive;
/// `e_gate_fj` integrates `.net()` on the ideal PWL gate sources, measuring
/// adiabatic ramp/RC dissipation rather than non-adiabatic CMOS `C_g V²` buffer energy).
pub const TH_EDGE_S: f64 = 25e-12;

/// Post-turn-off read delay after gate edge completion to sample charge injection, s.
pub const TH_QINJ_SETTLE_S: f64 = 250e-12;

/// Specification for one live Part 1 BSIM-CMG T/H transient deck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThDeckSpec {
    /// Short unique label.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Clock frequency, Hz.
    pub hz: f64,
    /// Supply voltage `V_dd`, V.
    pub vdd: f64,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Worst-corner `[V_2, V_4, V_6]` even-harmonic volt phasors injected on `vin_ev`.
    pub even: [Cx; 3],
    /// Whether to include dummy-switch cancellation & `Flavor::Slvt` leaky mutant branches.
    pub has_controls: bool,
}

/// Canonical `10`-deck Part 1 T/H characterization matrix:
/// `10 MHz 0.70 V` (`0..3`), `1 MHz 0.60 V` (`3..6`, `#5` with controls), and `1 MHz` derated (`6..10`).
pub fn th_deck_specs() -> [ThDeckSpec; 10] {
    let ev = pinned_worst_even_cx();
    let ev_070 = scale_phasors(ev[1][1], 0.70 / 0.60);
    let mk = |label, pick, hz, vdd, corner, temp, even, has_controls| ThDeckSpec {
        label,
        pick,
        hz,
        vdd,
        cond: Cond { corner, temp },
        even,
        has_controls,
    };
    [
        mk("10M-TT25-070V", 0, 10e6, 0.70, "TT", 25.0, ev[0][1], false),
        mk(
            "10M-SSm40-070V",
            0,
            10e6,
            0.70,
            "SS",
            -40.0,
            ev[0][0],
            false,
        ),
        mk(
            "10M-FF125-070V",
            0,
            10e6,
            0.70,
            "FF",
            125.0,
            ev[0][1],
            false,
        ),
        mk("1M-TT25-060V", 1, 1e6, 0.60, "TT", 25.0, ev[1][1], false),
        mk("1M-SSm40-060V", 1, 1e6, 0.60, "SS", -40.0, ev[1][0], false),
        mk("1M-FF125-060V", 1, 1e6, 0.60, "FF", 125.0, ev[1][1], true),
        mk("1M-SS85-060V", 1, 1e6, 0.60, "SS", 85.0, ev[1][1], false),
        mk("1M-FF85-060V", 1, 1e6, 0.60, "FF", 85.0, ev[1][1], false),
        mk("1M-SS125-070V", 1, 1e6, 0.70, "SS", 125.0, ev_070, false),
        mk("1M-FF125-070V", 1, 1e6, 0.70, "FF", 125.0, ev_070, false),
    ]
}

/// Measured BSIM-CMG antipodal T/H front-end perturbation injected into the
/// slow-loop comparator path (all zero == bit-identical to ideal `Antipodal`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrontEndPerturb {
    /// Odd-comparator error on high-plateau strobes (`v_target > 0.5 V_dd`, flat), V.
    pub odd_hi_v: f64,
    /// Odd-comparator error on low-plateau strobes (`v_target < 0.5 V_dd`, flat), V.
    pub odd_lo_v: f64,
    /// Odd-comparator error on falling-ramp strobes (measured at `θ = π/2`), V.
    pub odd_fall_v: f64,
    /// Odd-comparator error on rising-ramp strobes (measured at `θ = 3π/2`), V.
    pub odd_rise_v: f64,
    /// 8-point capacitive DC-averager voltage bias (settling + qinj + droop), V.
    pub dc_bias_v: f64,
    /// Differential antipodal odd-comparator `kT/C` noise `sqrt(kT / (2 C_h))`, V.
    pub sigma_ktc_odd_v: f64,
    /// 8-point capacitive DC-averager `kT/C` noise `sqrt(kT / (8 C_h))`, V.
    pub sigma_ktc_dc_v: f64,
}

impl FrontEndPerturb {
    /// Exact zero perturbation (ideal `Antipodal` strobing).
    pub const ZERO: Self = Self {
        odd_hi_v: 0.0,
        odd_lo_v: 0.0,
        odd_fall_v: 0.0,
        odd_rise_v: 0.0,
        dc_bias_v: 0.0,
        sigma_ktc_odd_v: 0.0,
        sigma_ktc_dc_v: 0.0,
    };

    /// Whether every field is strictly zero.
    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }
}

/// Complete BSIM-CMG transient metrics for one `(deck, C_h)` branch set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrontEndMetrics {
    /// Hold capacitance `C_h`, fF.
    pub cap_ff: f64,
    /// Worst flat-plateau tracking error `max(|ΔV_track_hi|, |ΔV_track_lo|)`, mV.
    pub track_flat_mv: f64,
    /// Worst mid-ramp tracking error `max(|ΔV_track_fall|, |ΔV_track_rise|)`, mV.
    pub track_mid_mv: f64,
    /// Peak charge-injection step `max_b |ΔV_qinj|`, mV.
    pub qinj_max_mv: f64,
    /// Signed high-plateau charge-injection step `ΔV_qinj_hi`, mV.
    pub qinj_hi_mv: f64,
    /// Worst half-cycle (`T/2`) droop `max_b |ΔV_droop_half|`, mV.
    pub droop_half_mv: f64,
    /// Worst `7T/8` DC-averager droop `max_b |ΔV_droop_dc|`, mV.
    pub droop_dc_mv: f64,
    /// Residual even-to-odd leakage `max_b |err_odd(1×) − err_odd(0×)|`, mV.
    pub even_to_odd_mv: f64,
    /// 8-point capacitive DC-averager total bias, mV.
    pub dc_bias_mv: f64,
    /// Analytical single-sample `σ_kTC = sqrt(kT / C_h)`, mV.
    pub sigma_ktc_mv: f64,
    /// Analytical differential `σ_kTC_diff = sqrt(kT / (2 C_h))`, mV.
    pub sigma_ktc_diff_mv: f64,
    /// Measured transient PWL gate-drive `.net()` ramp/RC dissipation per strobed cycle (`8` strobes), fJ
    /// (adiabatic gate source; a non-adiabatic CMOS buffer adds `~C_g V²` ~ `1 fJ/cycle`).
    pub e_gate_fj: f64,
    /// Measured transient sampling + charge-sharing energy per strobed cycle, fJ.
    pub e_sample_fj: f64,
    /// Max normalized hold-capacitor charge-integral consistency `|∫i_cap dt − C_h Δv| / (C_h V_dd)` across branches.
    pub kcl_rel_err: f64,
    /// Minimum per-branch passive dissipation `E_src − ΔU_cap`, fJ (must be `> 0`).
    pub min_branch_diss_fj: f64,
    /// Structured [`FrontEndPerturb`] ready for slow-loop propagation.
    pub perturb: FrontEndPerturb,
}

impl FrontEndMetrics {
    /// Convert measured transient `e_gate_fj` + `e_sample_fj` into [`FrontEndCost`].
    pub fn cost(&self) -> FrontEndCost {
        FrontEndCost {
            e_gate: self.e_gate_fj * 1e-15,
            e_sample: self.e_sample_fj * 1e-15,
        }
    }
}

/// Causal control branch metrics on the `1 MHz FF 125 °C 0.60 V` hot deck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThCausalControls {
    /// Hold capacitance `C_h`, fF.
    pub cap_ff: f64,
    /// Dummy-cancelled high-plateau `|ΔV_qinj|`, mV.
    pub dummy_qinj_hi_mv: f64,
    /// Dummy-cancelled peak `max(|ΔV_qinj_hi|, |ΔV_qinj_lo|)`, mV.
    pub dummy_qinj_max_mv: f64,
    /// Dummy-cancelled half-cycle droop `max(|hi|, |lo|)`, mV.
    pub dummy_droop_half_mv: f64,
    /// Leaky `Flavor::Slvt` mutant half-cycle droop `max(|hi|, |lo|)`, mV.
    pub slvt_droop_half_mv: f64,
    /// Leaky `Flavor::Slvt` mutant `7T/8` droop `max(|hi|, |lo|)`, mV.
    pub slvt_droop_dc_mv: f64,
}

/// Result of one Part 1 live BSIM-CMG T/H transient deck (`4` `C_h` values).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThDeckResult {
    /// Input deck specification.
    pub spec: ThDeckSpec,
    /// Per-`C_h` metrics (`[10, 25, 50, 100] fF`).
    pub caps: [FrontEndMetrics; 4],
    /// Causal control metrics (`Some` iff `spec.has_controls`).
    pub controls: Option<[ThCausalControls; 4]>,
}

/// Analytical thermal noise `(sqrt(kT/C_h), sqrt(kT/(2 C_h)), sqrt(kT/(8 C_h)))`, V.
pub fn ktc_noise_v(temp_c: f64, cap_f: f64) -> (f64, f64, f64) {
    let kt = KB_J_PER_K * (temp_c + 273.15);
    let (s1, s2, s8) = (kt / cap_f, kt / (2.0 * cap_f), kt / (8.0 * cap_f));
    (s1.sqrt(), s2.sqrt(), s8.sqrt())
}

fn rail_sources(prefix: &str, d: &Design, even: Option<[Cx; 3]>) -> String {
    let mut s = String::new();
    let mut prev = format!("{prefix}_0");
    let _ = writeln!(s, "V{prefix}_dc {prev} 0 {:e}", 0.5 * d.pick.vdd);
    let mut terms: Vec<(usize, Cx)> = d.bank.harmonics().map(|k| (k, d.target(k))).collect();
    if let Some(ev) = even {
        terms.extend(EVENS.into_iter().zip(ev));
    }
    let last = terms.len() - 1;
    for (idx, (k, ph)) in terms.into_iter().enumerate() {
        let next = if idx == last {
            prefix.to_string()
        } else {
            format!("{prefix}_{}", idx + 1)
        };
        let (amp, deg, f) = (ph.abs(), ph.arg().to_degrees() + 90.0, d.pick.f * k as f64);
        let _ = writeln!(
            s,
            "V{prefix}_h{k} {next} {prev} SIN(0 {amp:e} {f:e} 0 0 {deg:e})"
        );
        prev = next;
    }
    s
}

fn pulse_pwl(t_on: f64, t_off: f64, lo: f64, hi: f64) -> String {
    let (e1, e2) = (t_on + TH_EDGE_S, t_off + TH_EDGE_S);
    format!("PWL(0 {lo:e} {t_on:e} {lo:e} {e1:e} {hi:e} {t_off:e} {hi:e} {e2:e} {lo:e})")
}

#[allow(clippy::too_many_arguments)]
fn emit_tg_branch(
    out: &mut String,
    tag: &str,
    vin: &str,
    pair: &Pair,
    cap_f: f64,
    (t_on, t_samp): (f64, f64),
    vdd: f64,
    (metered, dummy): (bool, bool),
) {
    let (rc, rg) = (
        0.5 * CONTACT_OHM_FIN / TH_NFIN as f64,
        GATE_OHM_FIN / TH_NFIN as f64,
    );
    let ph_pfx = &tag[..2];
    let (phi_src, phib_src) = if metered {
        let (pn, pp) = (format!("phi_{tag}"), format!("phib_{tag}"));
        let _ = writeln!(out, "V{pn} {pn} 0 {}", pulse_pwl(t_on, t_samp, 0.0, vdd));
        let _ = writeln!(out, "V{pp} {pp} 0 {}", pulse_pwl(t_on, t_samp, vdd, 0.0));
        (pn, pp)
    } else {
        (format!("phi_{ph_pfx}"), format!("phib_{ph_pfx}"))
    };
    let in_node = if metered {
        let _ = writeln!(out, "Vms_{tag} {vin} in_{tag} 0");
        format!("in_{tag}")
    } else {
        vin.to_string()
    };
    let bp_node = if metered {
        let _ = writeln!(out, "Vbp_{tag} vdd bp_{tag} 0");
        format!("bp_{tag}")
    } else {
        "vdd".to_string()
    };
    let vh = format!("vh_{tag}");
    let ch_top = if metered {
        let _ = writeln!(out, "Vmc_{tag} {vh} ct_{tag} 0");
        format!("ct_{tag}")
    } else {
        vh.clone()
    };
    let _ = writeln!(out, "C_{tag} {ch_top} 0 {cap_f:e}");
    let _ = writeln!(out, "Srst_{tag} {vh} vmid rst_{ph_pfx} 0 sw_rst");
    let _ = writeln!(out, ".ic v({vh})={:e}", 0.5 * vdd);
    for (p, a, b, r) in [
        ("nx", in_node.as_str(), "nx", rc),
        ("ny", vh.as_str(), "ny", rc),
        ("ng", phi_src.as_str(), "ng", rg),
        ("px", in_node.as_str(), "px", rc),
        ("py", vh.as_str(), "py", rc),
        ("pg", phib_src.as_str(), "pg", rg),
    ] {
        let _ = writeln!(out, "R{p}_{tag} {a} {b}_{tag} {r:e}");
    }
    let (nd, pd) = (pair.nmos.with_nfin(TH_NFIN), pair.pmos.with_nfin(TH_NFIN));
    let (nx, ng, ny) = (
        format!("nx_{tag}"),
        format!("ng_{tag}"),
        format!("ny_{tag}"),
    );
    let (px, pg, py) = (
        format!("px_{tag}"),
        format!("pg_{tag}"),
        format!("py_{tag}"),
    );
    out.push_str(&nd.instance(&format!("n_{tag}"), &nx, &ng, &ny, "0"));
    out.push_str(&pd.instance(&format!("p_{tag}"), &px, &pg, &py, &bp_node));
    if dummy {
        let rg_d = GATE_OHM_FIN / TH_DUMMY_NFIN as f64;
        let _ = writeln!(out, "Rdng_{tag} {phib_src} dng_{tag} {rg_d:e}");
        let _ = writeln!(out, "Rdpg_{tag} {phi_src} dpg_{tag} {rg_d:e}");
        let dn = pair.nmos.with_nfin(TH_DUMMY_NFIN);
        let dp = pair.pmos.with_nfin(TH_DUMMY_NFIN);
        let (dng, dpg) = (format!("dng_{tag}"), format!("dpg_{tag}"));
        out.push_str(&dn.instance(&format!("dn_{tag}"), &vh, &dng, &vh, "0"));
        out.push_str(&dp.instance(&format!("dp_{tag}"), &vh, &dpg, &vh, &bp_node));
    }
}

/// Build the SPICE transient body (without header/control) and output vector list
/// for one [`ThDeckSpec`].
pub fn th_deck_body(
    spec: &ThDeckSpec,
    sram_pair: &Pair,
    slvt_pair: Option<&Pair>,
    d: &Design,
) -> (String, Vec<String>) {
    let t = 1.0 / spec.hz;
    let mut body = String::new();
    let _ = writeln!(body, ".model sw_rst sw(vt=0.5 vh=0.1 ron=1k roff=1e16)");
    let _ = writeln!(body, "Vmid vmid 0 {:e}", 0.5 * spec.vdd);
    body.push_str(&rail_sources("vin_ev", d, Some(spec.even)));
    body.push_str(&rail_sources("vin_cl", d, None));
    let phases: [(&str, f64, f64); 4] = [
        ("mf", 0.125 * t, 0.250 * t),
        ("lo", 0.375 * t, 0.500 * t),
        ("mr", 0.625 * t, 0.750 * t),
        ("hi", 0.875 * t, 1.000 * t),
    ];
    for &(ph, t_on, t_samp) in &phases {
        let _ = writeln!(
            body,
            "Vphi_{ph} phi_{ph} 0 {}",
            pulse_pwl(t_on, t_samp, 0.0, spec.vdd)
        );
        let _ = writeln!(
            body,
            "Vphib_{ph} phib_{ph} 0 {}",
            pulse_pwl(t_on, t_samp, spec.vdd, 0.0)
        );
        let roff = (t_on - 5.0 * TH_EDGE_S).max(TH_EDGE_S);
        let r1 = roff + TH_EDGE_S;
        let _ = writeln!(body, "Vrst_{ph} rst_{ph} 0 PWL(0 1 {roff:e} 1 {r1:e} 0)");
    }
    let mut vecs = vec!["v(vin_ev)".to_string(), "v(vin_cl)".to_string()];
    for (ci, &cap_ff) in TH_CAPS_FF.iter().enumerate() {
        let cap_f = cap_ff * 1e-15;
        for &(ph, t_on, t_samp) in &phases {
            let tev = format!("{ph}_ev_c{ci}");
            emit_tg_branch(
                &mut body,
                &tev,
                "vin_ev",
                sram_pair,
                cap_f,
                (t_on, t_samp),
                spec.vdd,
                (true, false),
            );
            for fmt in [
                "v(vh_{t})",
                "v(phi_{t})",
                "v(phib_{t})",
                "i(vphi_{t})",
                "i(vphib_{t})",
                "i(vms_{t})",
                "i(vbp_{t})",
                "i(vmc_{t})",
            ] {
                vecs.push(fmt.replace("{t}", &tev));
            }
            let tcl = format!("{ph}_cl_c{ci}");
            emit_tg_branch(
                &mut body,
                &tcl,
                "vin_cl",
                sram_pair,
                cap_f,
                (t_on, t_samp),
                spec.vdd,
                (false, false),
            );
            vecs.push(format!("v(vh_{tcl})"));
        }
        if spec.has_controls {
            let sp = slvt_pair.expect("SLVT pair for hot control deck");
            for &(ph, t_on, t_samp) in &[phases[1], phases[3]] {
                let (td, ts) = (format!("{ph}_dm_c{ci}"), format!("{ph}_sl_c{ci}"));
                emit_tg_branch(
                    &mut body,
                    &td,
                    "vin_ev",
                    sram_pair,
                    cap_f,
                    (t_on, t_samp),
                    spec.vdd,
                    (false, true),
                );
                emit_tg_branch(
                    &mut body,
                    &ts,
                    "vin_ev",
                    sp,
                    cap_f,
                    (t_on, t_samp),
                    spec.vdd,
                    (false, false),
                );
                vecs.extend([format!("v(vh_{td})"), format!("v(vh_{ts})")]);
            }
        }
    }
    (body, vecs)
}

/// Portable store key for one T/H transient deck covering model card + OSDI,
/// temperature, `V_dd`, frequency, even phasors, and full deck body.
pub fn th_store_key(tools: &Tools, spec: &ThDeckSpec, body: &str) -> Result<String, String> {
    let full = format!(
        "* th {} f={:e} vdd={:e} temp={:e} ev={:?}\n{body}",
        spec.label, spec.hz, spec.vdd, spec.cond.temp, spec.even
    );
    Ok(wire::key(
        "corner-th",
        spec.label,
        &portable_spec(tools, &full)?,
    ))
}

/// Convenience store-key helper for unit & key-distinctness tests.
pub fn th_key_for_tools(
    tools: &Tools,
    spec: &ThDeckSpec,
    pair: &Pair,
    d: &Design,
) -> Result<String, String> {
    let _ = bck::model_text(tools)?;
    let (body, _) = th_deck_body(spec, pair, None, d);
    th_store_key(tools, spec, &body)
}

/// Honest total `Δη_frontend` row for one `(pick, σ_comp, C_h)` combining
/// StrongARM comparator (`StrobeMode::Antipodal`) and real BSIM-CMG T/H energy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrontendEnergyRow {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Comparator noise σ, mV (`1.0` or `0.5`).
    pub sigma_mv: f64,
    /// Hold capacitance `C_h`, fF.
    pub cap_ff: f64,
    /// Real BSIM-CMG `E_gate + E_sample` per strobed cycle, fJ.
    pub th_fj: f64,
    /// Total loop + T/H energy `(lo, hi)`, fJ/cycle/rail.
    pub total_fj: (f64, f64),
    /// Incremental `Δη_frontend` vs `SingleEnded` at same `σ`, `(lo, hi)`.
    pub delta_eta_mode_fe: (f64, f64),
    /// Total `Δη_frontend` vs baseline `(SingleEnded, σ = 1 mV, no T/H)`, `(lo, hi)`.
    pub delta_eta_vs_base: (f64, f64),
}

/// Evaluate honest total `Δη_frontend` across `C_h ∈ {10, 25, 50, 100} fF` using
/// `TT 25 °C` BSIM-CMG T/H energies (`decks[0]` for `10 MHz`, `decks[3]` for `1 MHz`).
pub fn frontend_energy_trades(
    taus: &[[CornerTau; 5]; 2],
    decks: &[ThDeckResult; 10],
) -> Vec<FrontendEnergyRow> {
    let mut out = Vec::with_capacity(16);
    let specs = [
        (0, 0, 1.0e-3),
        (0, 0, 0.5e-3),
        (1, 3, 1.0e-3),
        (1, 3, 0.5e-3),
    ];
    for (pick, deck_idx, sigma_v) in specs {
        let d = design_for_tau(pick, taus[pick][0].tau_s);
        let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
        let base = COST.per_cycle_mode(&LOOP, StrobeMode::SingleEnded);
        let sc = (SLOW.noise / sigma_v).powi(2);
        let cost = Cost {
            comparison: (COST.comparison.0 * sc, COST.comparison.1 * sc),
            ..COST
        };
        let sl = Slow {
            noise: sigma_v,
            ..LOOP
        };
        let se = cost.per_cycle_mode(&sl, StrobeMode::SingleEnded);
        for m in &decks[deck_idx].caps {
            let fe = m.cost();
            let tot = cost.per_cycle_frontend(&sl, StrobeMode::Antipodal, fe);
            out.push(FrontendEnergyRow {
                pick,
                sigma_mv: sigma_v * 1e3,
                cap_ff: m.cap_ff,
                th_fj: fe.per_strobed_cycle() * 1e15,
                total_fj: (tot.0 * 1e15, tot.1 * 1e15),
                delta_eta_mode_fe: (-(tot.0 - se.0) / ct_v2, -(tot.1 - se.1) / ct_v2),
                delta_eta_vs_base: (-(tot.0 - base.0) / ct_v2, -(tot.1 - base.1) / ct_v2),
            });
        }
    }
    out
}
