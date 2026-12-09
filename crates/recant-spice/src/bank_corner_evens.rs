//! Issue #1562 (Refs #586) Part 3: `#1550` modeling disclosures:
//! 1. Live corner `C_stage(cond)` (`tgate_cap::max_over_swing` across all `5`
//!    `BOUNDING_CORNERS` × `2` picks = `30` `.ac` runs) combining active corner
//!    `c_device(cond, V_dd)` + SRAM TT Liberty `c_gates` + ASAP7 median wire
//!    `c_metal` (and BEOL `±15%` wire spread) vs `#1550`'s fixed `1.036296 fF`
//!    (`LVT TT` data), comparing the resulting `Δτ/τ` directly against Part 1's
//!    `±Δτ/τ` trim tolerance.
//! 2. True corner-derived even-trap vectors (`TrappedEnv::model_evens` built on
//!    corner `Ctx::new_at` at `after_waves = 0` + corner `measure_corner_switch`
//!    on `CORNER_SAFE_BANK`, both `trimmed` `pick_code` across all `8` extreme
//!    corner-pick pairs and leaky `Code(0)` at `1 MHz SS/FF 125 °C`), evaluated
//!    on corner `cell_steady` (`tick/400` 8-phase screen + worst-phase `tick/3200`
//!    confirm) and corner 8-phase blocks (`Ctx::new_at`, `ramp/40`,
//!    `Pattern::Random`, `after_waves = 1`), reporting BOTH `lo` and `hi` `#142`
//!    `G_rel` (`[Each, Shared] × [lo, hi]`) and disclosing `1 MHz 125 °C`
//!    high-leakage `kept0` (`51.31 / 63.72 pt`) and inherited rescued
//!    `Each == Shared` `η` (`bank_corner_g::PINNED_COUPLED_T_ETA[1][2]/[1][4]`).

use std::path::Path;
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_corner_block::{BlockCaseMetrics, corner_g_base};
use crate::bank_corner_g::BOUNDING_CORNERS;
use crate::bank_corner_margins::{CELL_WORKERS, LABELS, SCREEN_STEP, measure_fine};
use crate::bank_corner_real_trap::{EXTREME_CORNERS, resonant_prebias_ppm};
use crate::bank_corner_relock::CornerTau;
use crate::bank_cosim::Pattern;
use crate::bank_cosim_jobs::Ctx;
use crate::bank_cosim_wire as wire;
use crate::bank_margin::{self as bm, Error, RAMPS};
use crate::bank_margins as ms;
use crate::bank_one_mhz as om;
use crate::bank_trace::Stage;
use crate::bank_trap_cap::{self as tc, CapAct, CapCode};
use crate::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use crate::bank_trap_g as tg;
use crate::bank_trap_rails as rl;
use crate::clocks::TICKS;
use crate::harmonic::Even;
use crate::lal2_prefix as px;
use crate::lal2_wire::Quantile;
use crate::lal2_wire_report::{NETS, TAU};
use crate::ngspice_budget::{Ledger, recording};
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::s2lal_load::BUFFER_GATES;
use crate::steady_margins as sm;
use crate::tgate_cap;
use crate::vdd_flavor::{self as vf, Cond};
use crate::wire::Rc;
use crate::wire_preset;

/// Live corner `C_stage(cond)` decomposition for one `(pick, cond)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerCStageRow {
    /// Pick index (`0`: `10 MHz 0.70 V`, `1`: `1 MHz 0.60 V`).
    pub pick: usize,
    /// Bounding corner index into [`BOUNDING_CORNERS`].
    pub corner_idx: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Live BSIM-CMG `tgate_cap::max_over_swing` active TG output cap, fF.
    pub c_device_ff: f64,
    /// SRAM TT Liberty 3-gate buffer input load `3 * gate_cap(SRAM)`, fF.
    pub c_gates_ff: f64,
    /// Fixed ASAP7 median-net metal capacitance (`c_net + l.out.c + l.rail.c`), fF.
    pub c_metal_ff: f64,
    /// Real corner stage capacitance at nominal BEOL (`c_dev + c_gates + c_metal`), fF.
    pub c_stage_nom_ff: f64,
    /// Real corner stage capacitance at `-15%` BEOL wire spread, fF.
    pub c_stage_beol_lo_ff: f64,
    /// Real corner stage capacitance at `+15%` BEOL wire spread, fF.
    pub c_stage_beol_hi_ff: f64,
    /// Relative shift vs `#1550`'s fixed `Stage::of_data().c` (`1.036296 fF`), `%` (`[nom, -15% BEOL, +15% BEOL]`).
    pub delta_vs_1550_pct: [f64; 3],
    /// Corner stage `τ = R_on_max(cond) * C_stage_nom`, ps.
    pub tau_real_ps: f64,
}

/// True corner-derived even-trap evaluation row on `cell_steady` and 8-phase block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerEvenRow {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`].
    pub corner_idx: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Whether this row is leaky `Code(0)` on-resonance (`true`) or `trimmed` `pick_code` (`false`).
    pub leaky_code0: bool,
    /// Selected digital code on `CORNER_SAFE_BANK`.
    pub code: CapCode,
    /// Maximum 8-rail even harmonic `|V_2|` amplitude, mV.
    pub max_v2_mv: f64,
    /// Maximum 8-rail even harmonic `|V_4|` amplitude, mV.
    pub max_v4_mv: f64,
    /// Maximum 8-rail even harmonic `|V_6|` amplitude, mV.
    pub max_v6_mv: f64,
    /// Worst activation phase `0..8` on corner `cell_steady` (`tick/400`).
    pub worst_ph: usize,
    /// Corner `cell_steady` `tick/400` worst-phase ratio, × corner `2°` cost.
    pub cell_screen_x: f64,
    /// Corner `cell_steady` `tick/3200` worst-phase ratio, × corner `2°` cost.
    pub cell_3200_x: f64,
    /// Nominal 8-phase block metrics (`after_waves = 1`, `ramp/40`, `Random`).
    pub block_nom: BlockCaseMetrics,
    /// True corner even-trap 8-phase block metrics (full `[Each, Shared] × [lo, hi]` `g_rel`).
    pub block_evens: BlockCaseMetrics,
}

/// Exact fixed metal capacitance `c_net_f + l.out.c + l.rail.c` (F) from
/// `wire_preset` (`Cell::Buffer`, `Quantile::Median`).
pub fn fixed_stage_metal_f() -> Result<f64, String> {
    let r = wire_preset::tau_row(TAU)?;
    let rows = crate::wire_nets::parse(NETS)?;
    let rc = Rc::asap7();
    let l = wire_preset::load(Cell::Buffer, Quantile::Median, &r, &rows, &rc)?;
    Ok(r.num("c_net_f")? + l.out.c + l.rail.c)
}

fn read_single_f64(p: &Path) -> Option<f64> {
    std::fs::read_to_string(p)
        .ok()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite() && *x > 0.0)
}

/// Measure or replay live BSIM-CMG corner `C_stage(cond)` via
/// [`tgate_cap::max_over_swing`] across all `5` [`BOUNDING_CORNERS`] × `2` picks
/// (`30` `.ac` runs total, cached in `root/bank-tgate`).
pub fn measure_corner_c_stage(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
) -> Result<[[CornerCStageRow; 5]; 2], String> {
    let (cosim, tg_dir) = (root.join("bank-cosim"), root.join("bank-tgate"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&tg_dir).map_err(|e| format!("{}: {e}", tg_dir.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let stage_ref = Stage::of_data()?;
    let c_metal = fixed_stage_metal_f()?;
    let mut out: [[Option<CornerCStageRow>; 5]; 2] = Default::default();

    for (ci, &cond) in BOUNDING_CORNERS.iter().enumerate() {
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond)?;
        let c_gates = BUFFER_GATES as f64 * b.setup.gate_cap;
        for (pick, slot) in out.iter_mut().enumerate() {
            let vdd = px::PICKS[pick].vdd;
            let mut spec = String::new();
            for v_in in [0.0, vdd / 2.0, vdd] {
                let dk = tgate_cap::deck(b.tools(), &b.tg.tg, vdd, cond.temp, v_in, 1);
                spec.push_str(&tco::portable_spec(b.tools(), &dk)?);
                spec.push('\n');
            }
            let tag = format!("sram-{}-{:.0}c-{:.2}v", cond.corner, cond.temp, vdd);
            let cp = tg_dir.join(format!("{}.txt", wire::key("corner-tgcap", &tag, &spec)));
            let c_dev = if let Some(val) = read_single_f64(&cp) {
                val
            } else {
                let val = tgate_cap::max_over_swing(b.tools(), &b.tg.tg, vdd, cond.temp, 1)?;
                std::fs::write(&cp, format!("{val:e}\n"))
                    .map_err(|e| format!("{}: {e}", cp.display()))?;
                val
            };
            let c_nom = c_dev + c_gates + c_metal;
            let c_lo = c_dev + c_gates + 0.85 * c_metal;
            let c_hi = c_dev + c_gates + 1.15 * c_metal;
            let pct = |c: f64| 100.0 * (c / stage_ref.c - 1.0);
            let row = CornerCStageRow {
                pick,
                corner_idx: ci,
                cond,
                c_device_ff: c_dev * 1e15,
                c_gates_ff: c_gates * 1e15,
                c_metal_ff: c_metal * 1e15,
                c_stage_nom_ff: c_nom * 1e15,
                c_stage_beol_lo_ff: c_lo * 1e15,
                c_stage_beol_hi_ff: c_hi * 1e15,
                delta_vs_1550_pct: [pct(c_nom), pct(c_lo), pct(c_hi)],
                tau_real_ps: taus[pick][ci].r_on_max_ohm * c_nom * 1e12,
            };
            eprintln!(
                "  P3A {} | {} {:>5.1}C | c_dev={:.4} c_g={:.4} c_m={:.4} -> C_nom={:.4} fF (BEOL=[{:.4}, {:.4}] fF) | dC_vs_1550=[{:+.2}%, {:+.2}%, {:+.2}%] | tau_real={:.4}ps (vs {:.4}ps)",
                LABELS[pick],
                cond.corner,
                cond.temp,
                row.c_device_ff,
                row.c_gates_ff,
                row.c_metal_ff,
                row.c_stage_nom_ff,
                row.c_stage_beol_lo_ff,
                row.c_stage_beol_hi_ff,
                row.delta_vs_1550_pct[0],
                row.delta_vs_1550_pct[1],
                row.delta_vs_1550_pct[2],
                row.tau_real_ps,
                taus[pick][ci].tau_s * 1e12,
            );
            slot[ci] = Some(row);
        }
    }
    Ok(out.map(|r| r.map(|x| x.unwrap())))
}

fn max_evens_mv(evens: &[Even; TICKS], vdd: f64) -> (f64, f64, f64) {
    let mut m = [0.0f64; 3];
    for e in evens {
        for q in 0..3 {
            m[q] = m[q].max(e.amp[q] * vdd * 1e3);
        }
    }
    (m[0], m[1], m[2])
}

#[allow(clippy::too_many_arguments)]
fn eval_one_even_vector(
    b: &crate::s2lal_sweep::Bench,
    cx_after1: &Ctx,
    (cosim, margin): (&Path, &Path),
    (pick, ci, cond): (usize, usize, Cond),
    (leaky_code0, code, evens): (bool, CapCode, &[Even; TICKS]),
    ledger: &Ledger,
) -> Result<CornerEvenRow, String> {
    let (vdd, ramp, ref3) = (px::PICKS[pick].vdd, RAMPS[pick], Error::Phase(3, 2.0));
    let mut sjobs = vec![(ramp, None), (ramp, Some(Error::None)), (ramp, Some(ref3))];
    sjobs.extend((0..TICKS).map(|a| (ramp, Some(Error::Evens(rl::rot_evens(evens, a))))));
    let sr = sm::measure(b, (vdd, false), margin, &sjobs, SCREEN_STEP)?;
    let spts = sm::points(&sr);
    let two400 = ms::rise_of(&spts, ramp, ref3).unwrap();
    let erises = tg::rises_evens(&spts, ramp, evens).ok_or("missing even screen rises")?;
    let (worst_ph, cell_screen_x) = tg::worst_budget(&erises, two400);
    let worst_ev = Error::Evens(rl::rot_evens(evens, worst_ph));
    let fjobs = [
        (ramp, None),
        (ramp, Some(Error::None)),
        (ramp, Some(ref3)),
        (ramp, Some(worst_ev)),
    ];
    let fr = measure_fine(b, vdd, margin, &fjobs, CELL_WORKERS)?;
    let fpts = sm::points(&fr);
    let two3200 = ms::rise_of(&fpts, ramp, ref3).unwrap();
    let cell_3200_x = bm::rise(&fpts, ramp, worst_ev).unwrap() / two3200;

    let t_nom = cx_after1.timing;
    let t_ev = t_nom.with_shape(Error::Evens(*evens).shape());
    let blks = recording(ledger, || {
        cx_after1.blocks_at(cosim, Pattern::Random, &[t_nom, t_ev])
    })?;
    let (del0, kept0) = rl::block_energy(&blks[0]);
    let gb = corner_g_base(pick, ci, del0, kept0);
    let to_m = |blk: &crate::bank_cosim_jobs::Block| {
        let (dj, kj) = rl::block_energy(blk);
        BlockCaseMetrics {
            functional: blk.outcome.functional(),
            used: blk.outcome.used(),
            del_j: dj,
            kept_j: kj,
            kept_pt: 100.0 * kj / del0,
            g_rel: gb.g(kj, dj, 0.0),
        }
    };
    let (max_v2_mv, max_v4_mv, max_v6_mv) = max_evens_mv(evens, vdd);
    Ok(CornerEvenRow {
        pick,
        corner_idx: ci,
        cond,
        leaky_code0,
        code,
        max_v2_mv,
        max_v4_mv,
        max_v6_mv,
        worst_ph,
        cell_screen_x,
        cell_3200_x,
        block_nom: to_m(&blks[0]),
        block_evens: to_m(&blks[1]),
    })
}

/// Run or replay Part 3B: true corner-derived even-trap vectors across all `8`
/// extreme corner-pick pairs (`trimmed` `pick_code` on `CORNER_SAFE_BANK`) plus
/// the `2` leaky `Code(0)` states at `1 MHz SS/FF 125 °C` (`10` rows total).
pub fn run_corner_evens(root: &Path, ledger: &Ledger) -> Result<Vec<CornerEvenRow>, String> {
    let (cosim, trap, margin) = (
        root.join("bank-cosim"),
        root.join("bank-trap"),
        root.join("steady-margins"),
    );
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&trap).map_err(|e| format!("{}: {e}", trap.display()))?;
    std::fs::create_dir_all(&margin).map_err(|e| format!("{}: {e}", margin.display()))?;
    let tools = asap7::tools_dir();
    let t0 = Instant::now();
    let mut rows = Vec::with_capacity(10);

    for (ci, &cond) in EXTREME_CORNERS.iter().enumerate() {
        for (pick, &label) in LABELS.iter().enumerate() {
            let tc0 = Instant::now();
            let vdd = px::PICKS[pick].vdd;
            let mut plain = Ctx::new_at(&tools, &cosim, pick, cond)?;
            (plain.after_waves, plain.steps_per_ramp, plain.threads) = (0, None, 2);
            let sw = tco::measure_corner_switch(
                plain.bench.tools(),
                &plain.bench.setup.pair.nmos,
                tc::CONTACT_OHM_FIN,
                vdd,
                cond.temp,
                Some(&trap),
            )?
            .sw;
            let env = recording(ledger, || {
                TrappedEnv::build(&plain, &cosim, om::CM, sw, &CORNER_SAFE_BANK, true)
            })?;
            let trim = tco::directional_trim(286.0, 0.25, tc::BIAS_12_PCT, tc::PREBIAS_PPM);
            let code = tc::pick_code(&env.trapped, &CORNER_SAFE_BANK, &env.sw, 286.0, trim);
            let pl = tc::drifted_plant(&env.trapped, 286.0, tc::PREBIAS_PPM);
            let ev_trim = env.model_evens(&pl, CapAct::new(&CORNER_SAFE_BANK, &env.sw, code));

            let mut cx1 = Ctx::new_at(&tools, &cosim, pick, cond)?;
            (cx1.after_waves, cx1.steps_per_ramp, cx1.threads) = (1, None, 2);
            let row = eval_one_even_vector(
                &plain.bench,
                &cx1,
                (&cosim, &margin),
                (pick, ci, cond),
                (false, code, &ev_trim),
                ledger,
            )?;
            eprintln!(
                "  P3B [{:.1}s {:.1}s] {} | {} {:>5.1}C trimmed({:?}) | maxV=[{:.3},{:.3},{:.3}]mV | cell(ph={} scr={:.4}x 3200={:.4}x) | blk(ok={} u={:.4} k0={:.4}pt k={:.4}pt G={:.6?})",
                tc0.elapsed().as_secs_f64(),
                t0.elapsed().as_secs_f64(),
                label,
                cond.corner,
                cond.temp,
                row.code,
                row.max_v2_mv,
                row.max_v4_mv,
                row.max_v6_mv,
                row.worst_ph,
                row.cell_screen_x,
                row.cell_3200_x,
                row.block_evens.functional,
                row.block_evens.used,
                row.block_nom.kept_pt,
                row.block_evens.kept_pt,
                row.block_evens.g_rel,
            );
            rows.push(row);

            if pick == 1 && (ci == 1 || ci == 3) {
                let tc1 = Instant::now();
                let pre = resonant_prebias_ppm(
                    &env.trapped,
                    &CORNER_SAFE_BANK,
                    &env.sw,
                    CapCode::Code(0),
                );
                let pl0 = tc::drifted_plant(&env.trapped, 0.0, pre);
                let ev0 = env.model_evens(
                    &pl0,
                    CapAct::new(&CORNER_SAFE_BANK, &env.sw, CapCode::Code(0)),
                );
                let r0 = eval_one_even_vector(
                    &plain.bench,
                    &cx1,
                    (&cosim, &margin),
                    (pick, ci, cond),
                    (true, CapCode::Code(0), &ev0),
                    ledger,
                )?;
                eprintln!(
                    "  P3B [{:.1}s {:.1}s] {} | {} {:>5.1}C leaky-Code(0) | maxV=[{:.3},{:.3},{:.3}]mV | cell(ph={} scr={:.4}x 3200={:.4}x) | blk(ok={} u={:.4} k0={:.4}pt k={:.4}pt G={:.6?})",
                    tc1.elapsed().as_secs_f64(),
                    t0.elapsed().as_secs_f64(),
                    label,
                    cond.corner,
                    cond.temp,
                    r0.max_v2_mv,
                    r0.max_v4_mv,
                    r0.max_v6_mv,
                    r0.worst_ph,
                    r0.cell_screen_x,
                    r0.cell_3200_x,
                    r0.block_evens.functional,
                    r0.block_evens.used,
                    r0.block_nom.kept_pt,
                    r0.block_evens.kept_pt,
                    r0.block_evens.g_rel,
                );
                rows.push(r0);
            }
        }
    }
    Ok(rows)
}
