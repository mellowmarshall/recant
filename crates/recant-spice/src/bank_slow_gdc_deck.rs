//! Deck builders and segment execution helpers for the live `ngspice 45.2`
//! 2LAL `SymTree` DC-acquisition bench ([`crate::bank_slow_gdc_bench`], issue
//! #1139, #586 Fix C3).

use crate::bank::{Cx, Design, ORDER};
use crate::bank_cosim::{self as bc, Drive, Split, theta};
use crate::bank_cosim_deck::{self as deck, Rail};
use crate::bank_slow::STROBES;
use crate::bank_slow_block_seg::{block_states, prints, read_prints, restart};
use crate::bank_slow_run::{Cycle, strobe_time};
use crate::clocks::Timing;
use crate::devices::Pair;
use crate::energy;
use crate::lal2_chain::{Chain, Kind, Load as ChainLoad, Op, Signal};
use crate::s2lal_sweep::Bench as CellBench;
use crate::s2lal_tran::{Run, col, steered_threads};
use std::ops::Range;

/// Banked rail phase.
pub const PHASE: usize = 0;

/// Even-harmonic trap motional capacitance, F (`#383` pick).
pub const TRAP_CM: f64 = 100e-15;

/// Share of `C_REF = 20 pF` carried by pure `SymTree` XOR gates (matching Gate
/// 3's 4-way rotated prefix-slice `G_dc ≈ 0.88–0.95 mS`).
pub const SYMTREE_SHARE: f64 = 0.235;

/// Target `G_dc` for standalone compact shunt loading (center of Gate 3's
/// `0.880–0.953 mS`), S.
pub const TARGET_G_DC: f64 = 0.9165e-3;

/// Steps per cycle in 8-cycle 152-FinFET calibration legs (`h = 97.7 ps`).
pub const CAL_STEPS: usize = 1024;

/// Steps per cycle in 1,024-cycle closed-loop segments (`h = 48.8 ps`, keeping
/// `(ω₉ h)² / 12 = 63 ppm << 286 ppm` 9th-harmonic resonator bandwidth).
pub const CLOSED_STEPS: usize = 2048;

/// DC current step for live `G_dc` / `C_DC` perturbation, A.
pub const DI_MEAS: f64 = -500e-9;

/// Cycles per live perturbation leg.
pub const MEAS_CYCLES: usize = 8;

/// Settled averaging window of a perturbation leg.
pub const MEAS_WINDOW: Range<usize> = 4..8;

/// Estimated memory per single-rail segment, bytes.
pub const SEG_BYTES: u64 = 192 << 20;

/// 4-cycle periodic 2-stage 4-way-balanced `SymTree` XOR chain on `φ0`:
/// stage `sf` (level `0`, forward on `φ0`, reverse on `φ2`) and stage `sr`
/// (level `−2`, forward on `φ6`, reverse on `φ0`).
pub fn symtree_unit_chain(cycles: usize) -> Result<Chain, String> {
    let n = cycles + 2;
    let a: Vec<Option<bool>> = (0..n).map(|w| Some((w & 1) == 1)).collect();
    let b: Vec<Option<bool>> = (0..n).map(|w| Some(((w >> 1) & 1) == 1)).collect();
    let q: Vec<Option<bool>> = a
        .iter()
        .zip(&b)
        .map(|(x, y)| Some(x.unwrap() != y.unwrap()))
        .collect();
    let drv = |name: &str, level: isize, values: &[Option<bool>]| Signal {
        name: name.into(),
        level,
        kind: Kind::Driven,
        values: values.to_vec(),
    };
    let chain = Chain {
        cycles,
        symtree: true,
        signals: vec![
            drv("af", -1, &a),
            drv("bf", -1, &b),
            drv("af2", 1, &a),
            drv("bf2", 1, &b),
            Signal {
                name: "sf".into(),
                level: 0,
                kind: Kind::Stage {
                    op: Op::Xor,
                    fwd: vec!["af".into(), "bf".into()],
                    rev: vec!["af2".into(), "bf2".into()],
                    gated: None,
                },
                values: q.clone(),
            },
            drv("ar", -3, &a),
            drv("br", -3, &b),
            drv("ar2", -1, &a),
            drv("br2", -1, &b),
            Signal {
                name: "sr".into(),
                level: -2,
                kind: Kind::Stage {
                    op: Op::Xor,
                    fwd: vec!["ar".into(), "br".into()],
                    rev: vec!["ar2".into(), "br2".into()],
                    gated: None,
                },
                values: q,
            },
        ],
        loads: vec![
            ChainLoad {
                from: "sf".into(),
                ph: 1,
            },
            ChainLoad {
                from: "sr".into(),
                ph: 7,
            },
        ],
        ..Chain::default()
    };
    chain.check()?;
    Ok(chain)
}

/// Real ASAP7 SRAM `0.70 V` BSIM-CMG `SymTree` activation + helper-clamp shunt
/// gated by exact periodic 2LAL `D_7` and `č_7 = Vdd − D_7` waveforms:
/// `Nact`/`Pact` + `Ncl` conduct to ground at `θ = ±135°`, `Ncl_flat` carries
/// the low-flat clamp path (`cl0 = Vdd`), and `Phi_flat` models the symmetric
/// high-flat stage-T-gate coupling to `Vdd`, reproducing the full 2-stage
/// `SymTree` chain's live `G_dc` (`≈ 0.92 mS`) with exact BSIM-CMG physics.
pub fn symtree_shunt_body(pair: &Pair, t: &Timing) -> String {
    let scaled = pair.with_nfin(4);
    let flat_n = pair.nmos.with_nfin(1);
    let flat_p = pair.pmos.with_nfin(1);
    let (tk, rm, vdd, cyc) = (t.tick(), t.ramp, t.vdd, t.cycle());
    let (t1, t1e, t3, t3e) = (tk, tk + rm, 3.0 * tk, 3.0 * tk + rm);
    let (t5, t5e, t7, t7e) = (5.0 * tk, 5.0 * tk + rm, 7.0 * tk, 7.0 * tk + rm);
    format!(
        "Vph{PHASE} ph{PHASE} 0 0\n\
         Vact vg_act 0 PWL(0 {vdd:e} {t5:e} {vdd:e} {t5e:e} 0 {t7:e} 0 {t7e:e} {vdd:e} {cyc:e} {vdd:e} r=0)\n\
         Vcl cl0 0 PWL(0 0 {t5:e} 0 {t5e:e} {vdd:e} {t7:e} {vdd:e} {t7e:e} 0 {cyc:e} 0 r=0)\n\
         Vhi cl_hi 0 PWL(0 {vdd:e} {t1:e} {vdd:e} {t1e:e} 0 {t3:e} 0 {t3e:e} {vdd:e} {cyc:e} {vdd:e} r=0)\n\
         {}{}{}{}{}\
         Cp sym_p 0 0.25e-15\n\
         .nodeset v(sym_p)=0\n",
        scaled
            .nmos
            .instance("act", &format!("ph{PHASE}"), "vg_act", "sym_p", "0"),
        scaled
            .pmos
            .instance("actp", &format!("ph{PHASE}"), "0", "sym_p", "vdd"),
        scaled.nmos.instance("cl", "sym_p", "cl0", "0", "0"),
        flat_n.instance("clflat", &format!("ph{PHASE}"), "cl0", "0", "0"),
        flat_p.instance("hiflat", &format!("ph{PHASE}"), "cl_hi", "vdd", "vdd"),
    )
}

/// Ideal harmonic target-wave voltage source expression for `Vph0` with
/// optional DC offset `dv0` (V), used for open-loop shunt calibration.
pub fn ideal_rail_source(d: &Design, t: &Timing, dv0: f64) -> String {
    let tp = t.peak(PHASE);
    let mut expr = format!("{:e}", 0.5 * d.pick.vdd + dv0);
    for k in d.bank.harmonics() {
        let tk = d.target(k);
        let ph = -d.w(k) * tp + tk.arg();
        expr.push_str(&format!(
            "+({:e})*cos({:e}*time+({ph:e}))",
            tk.abs(),
            d.w(k)
        ));
    }
    format!("Bph{PHASE}_src ph{PHASE}_src 0 V = {expr}\nVph{PHASE} ph{PHASE} ph{PHASE}_src 0\n")
}

/// Solve `ratio = 1 − u (1 − exp(−1 / u))` for `u = τ_dc / T` (in cycles) from
/// the cycle-0 mean step fraction `ratio = ΔV_avg(0) / ΔV_∞` (`0 < ratio < 1`).
pub fn solve_cycle0_tau(ratio: f64) -> f64 {
    let f = |u: f64| 1.0 - u * (1.0 - (-1.0 / u).exp());
    let (mut lo, mut hi) = (1e-4_f64, 1e3_f64);
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if f(mid) > ratio {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

pub(crate) fn bank_states(d: &Design, has_rest: bool) -> Vec<String> {
    let mut v = vec![format!("bk{PHASE}")];
    for m in 0..d.res.len() {
        v.extend([format!("x{PHASE}_{m}"), format!("b{PHASE}_{m}")]);
    }
    if has_rest {
        v.push(format!("l{PHASE}"));
    }
    v
}

/// Shift `.ic` values of the DC rail capacitors (`bk0`, `b0_m`, `l0`) by `dv`.
pub fn shift_dc_ic(text: &str, dv: f64) -> String {
    if dv == 0.0 {
        return text.to_string();
    }
    let is_dc_cap = |node: &str| {
        node == format!("bk{PHASE}")
            || node == format!("l{PHASE}")
            || node.starts_with(&format!("b{PHASE}_"))
    };
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(".ic ") {
            let toks: Vec<String> = rest
                .split_whitespace()
                .map(|tok| {
                    if let Some((lhs, rhs)) = tok.split_once('=')
                        && let Some(node) = lhs.strip_prefix("v(").and_then(|s| s.strip_suffix(')'))
                        && is_dc_cap(node)
                        && let Ok(val) = rhs.parse::<f64>()
                    {
                        return format!("{lhs}={:e}", val + dv);
                    }
                    tok.to_string()
                })
                .collect();
            out.push_str(".ic ");
            out.push_str(&toks.join(" "));
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

pub(crate) fn extract_cycles(
    d: &Design,
    t: &Timing,
    time: &[f64],
    node: &[f64],
    first: usize,
    len: usize,
) -> Vec<Cycle> {
    (0..len)
        .map(|n| {
            let (a, b) = (n as f64 * t.cycle(), (n + 1) as f64 * t.cycle());
            let pts = bc::span(time, &[node], a, b);
            let h = bc::harmonics(&pts, t, PHASE, ORDER);
            let band = pts
                .iter()
                .map(|(x, _)| {
                    let th = theta(t, PHASE, *x);
                    let y: f64 = h
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(|(k, v)| (*v * Cx::polar(1.0, k as f64 * th)).re)
                        .sum();
                    (h[0].re + y - d.target_at(th)).abs()
                })
                .fold(0.0, f64::max)
                / d.pick.vdd;
            let strobed = (0..STROBES)
                .map(|j| {
                    let x = strobe_time(t, PHASE, first + n, j) - first as f64 * t.cycle();
                    energy::interp(time, node, x)
                })
                .collect();
            Cycle {
                v: h,
                band,
                strobed,
            }
        })
        .collect()
}

/// Run one coupled `ngspice 45.2` segment of `len` cycles on `bk0` at `steps`
/// steps/cycle and return its per-cycle harmonics/strobes plus start/end states.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn run_coupled_deck(
    cell: &CellBench,
    d: &Design,
    t: &Timing,
    body: &str,
    split: &Split,
    drive: &Drive,
    i_drift: f64,
    (len, first, init, keep_block, steps): (
        usize,
        usize,
        Option<(&[(String, f64)], f64)>,
        bool,
        usize,
    ),
) -> Result<(Vec<Cycle>, Vec<(String, f64)>, Vec<(String, f64)>), String> {
    let rail = Rail {
        ph: PHASE,
        split,
        drive: deck::sines(d, t, PHASE, drive),
        even: None,
    };
    let mut own = deck::deck(body, d, t, &[rail])?;
    if i_drift != 0.0 {
        own.push_str(&format!("Idrift bk{PHASE} 0 DC {i_drift:e}\n"));
    }
    let mut names = bank_states(d, split.rest.c > 0.0);
    if keep_block {
        names.extend(block_states(body));
    }
    let text = match init {
        None => own,
        Some((st, _)) if !st.is_empty() => restart(&own, st),
        Some((_, dv0_shift)) => shift_dc_ic(&own, dv0_shift),
    };
    let kept: Vec<String> = names.iter().map(|n| format!("v({n})")).collect();
    let cols = vec!["time".into(), format!("v(bk{PHASE})")];
    let run = Run {
        title: "gdc slow loop segment",
        temp: cell.setup.temp,
        vdd: t.vdd,
        tstop: len as f64 * t.cycle(),
        tmax: t.cycle() / steps as f64,
        saved: Some(&kept),
    };
    let steer = prints(&names);
    let (tab, out) = crate::ngspice::sized_by_default(SEG_BYTES, || {
        steered_threads(cell.tools(), &run, 1, &text, ("", &steer), &cols)
    })?;
    let (start_st, end_st) = read_prints(&out, &names)?;
    let time = col(&tab, "time")?;
    let node = col(&tab, &format!("v(bk{PHASE})"))?;
    Ok((
        extract_cycles(d, t, time, node, first, len),
        start_st,
        end_st,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symtree_unit_chain_passes_all_timing_and_null_checks() {
        let chain = symtree_unit_chain(32).expect("valid symtree chain");
        assert!(chain.symtree);
        assert_eq!(chain.cycles, 32);
        assert_eq!(chain.loads.len(), 2);
    }

    #[test]
    fn shift_dc_ic_updates_only_dc_rail_capacitors() {
        let deck = ".ic v(bk0)=3.5e-1 v(x0_0)=1.0e-3 v(b0_0)=3.5e-1 v(l0)=3.5e-1\nR0 bk0 0 1k\n";
        let shifted = shift_dc_ic(deck, 1e-3);
        assert!(shifted.contains("v(bk0)=3.51e-1"));
        assert!(shifted.contains("v(x0_0)=1.0e-3"));
        assert!(shifted.contains("v(b0_0)=3.51e-1"));
        assert!(shifted.contains("v(l0)=3.51e-1"));
    }

    #[test]
    fn cycle0_tau_solver_inverts_first_order_step_average() {
        for tau in [0.25_f64, 0.62, 1.5, 4.0] {
            let r = 1.0 - tau * (1.0 - (-1.0 / tau).exp());
            let got = solve_cycle0_tau(r);
            assert!((got - tau).abs() < 1e-9, "tau={tau} got={got}");
        }
    }
}
