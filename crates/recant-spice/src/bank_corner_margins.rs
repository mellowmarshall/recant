//! Issue #1537 (Refs #586) Part 1: Steady PVT corner harmonic margins
//! (`cell_steady`, `tick/3200`, `AFTER = 1`) across the 4 extreme corners
//! (`SS`/`FF` × `{−40, 125 °C}`) and both picks (`10 MHz SRAM 0.70 V`,
//! `1 MHz SRAM 0.60 V`).
//!
//! Uses `vdd_flavor::bench` (`SRAM` now fits `dvtshift` at both `TT 25 °C`
//! and `SS 100 °C` via `vdd_flavor::fit_corner` (#2098), while `SRAM FF`
//! keeps the TT-fitted shift; the pinned `#1537` / `#1489` / `#1826` SS
//! tables in `bank_corner_margins_pins.rs`, `bank_corner_real_trap_586.rs`,
//! and `bank_corner_frontend_586.rs` were recorded under the prior TT-fitted
//! shift — re-pinning them is follow-up work), `steady_margins::measure`
//! for `tick/400` screening, and `cell_steady::measure` under
//! `ngspice::sized(FINE_CELL_BYTES, ...)` for metered `tick/3200` runs with
//! conservation and drift checks. Store keys come from `steady_key` (which
//! carries temperature, setup/shift fingerprint, corner card, and OSDI binary).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_anchor as ba;
use crate::bank_block_control as bbc;
use crate::bank_card_key as bck;
use crate::bank_corner_margins_pins as pins;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_cosim_jobs::Ctx;
use crate::bank_margin::{self as bm, AMP_ERRORS, Error, HARMONICS, PHASE_ERRORS, Point, RAMPS};
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_one_mhz as om;
use crate::bank_step::{Step, kept_card};
use crate::bank_trap_cap::{self as tc, CapAct, CapCode, CapTrim};
use crate::bank_trap_corners::{self as tco, TrappedEnv};
use crate::bank_trap_g as tg;
use crate::bank_trap_rails as rl;
use crate::cell_steady::{self, Steady};
use crate::clocks::TICKS;
use crate::harmonic::Even;
use crate::lal2_prefix as px;
use crate::lal2_sweep::CELL;
use crate::ngspice;
use crate::ngspice_budget::{Ledger, recording};
use crate::s2lal_cache::Cache;
use crate::s2lal_sweep::Bench;
use crate::steady_margins as sm;
use crate::vdd_flavor::{self as vf, Cond};

/// Pick display labels (`[10 MHz SRAM 0.70 V, 1 MHz SRAM 0.60 V]`).
pub const LABELS: [&str; 2] = ["10 MHz SRAM 0.70 V", "1 MHz SRAM 0.60 V"];

/// Metered `tick/3200` `cell_steady` memory estimate (`256 MiB` vs `216.004 MiB` peak).
pub const FINE_CELL_BYTES: u64 = 256 << 20;

/// Fine steady step (`tick/3200`, trapezoidal) for margin derivation and confirmation.
pub const FINE_STEP: Step = Step::trap(3200);

/// Screening steady step (`tick/400`, trapezoidal) for joint and even pre-screens.
pub const SCREEN_STEP: Step = Step::trap(400);

/// Number of top joint sign patterns confirmed at [`FINE_STEP`] after [`SCREEN_STEP`].
pub const TOP_CONFIRM: usize = 4;

/// Worker count for metered [`FINE_STEP`] cell-bench runs (`1` OpenMP thread each).
pub const CELL_WORKERS: usize = 12;

/// 16 sign patterns `(pflip, aflip)` screened at `PRIMARY_JOINT_SHARE = 0.15`
/// (matching `tests/spice/bank_anchor.rs::goal1_joint_curve_sparse`).
pub const JOINT_SCREEN_PATS: [(u8, u8); 16] = [
    (0, 0),
    (15, 15),
    (3, 9),
    (3, 15),
    (0, 15),
    (15, 0),
    (5, 10),
    (10, 5),
    (3, 8),
    (3, 11),
    (12, 9),
    (1, 9),
    (2, 9),
    (7, 9),
    (0, 9),
    (15, 9),
];

/// Complete Part 1 steady margin characterization for one `(pick, cond)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerMarginRow {
    /// Pick index (`0`: `10 MHz SRAM 0.70 V`, `1`: `1 MHz SRAM 0.60 V`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`].
    pub corner_idx: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Whether nominal ideal-9 bank passed `cell_steady` `functional()`.
    pub nom_functional: bool,
    /// Nominal ideal-9 bank `used()` margin fraction on `cell_steady`.
    pub nom_used: f64,
    /// Own `2°` cost (`Error::Phase(3, 2.0)` rise), fraction of `D`.
    pub two_deg_cost: f64,
    /// Own `−2°` rise (`Error::Phase(3, -2.0)`), fraction of `D`.
    pub neg_two_deg_cost: f64,
    /// Derived `k = 3..9` phase (`°`) and amplitude (fraction) margin set.
    pub set: Set,
    /// Worst ratio of [`JOINT_SCREEN_PATS`] at `tick/400` (`PRIMARY_JOINT_SHARE = 0.15`).
    pub joint_screen_x: f64,
    /// Worst `(pflip, aflip)` of [`JOINT_SCREEN_PATS`] at `tick/400`.
    pub joint_screen_pat: (u8, u8),
    /// Worst ratio of top-4 confirmed patterns at `tick/3200`.
    pub joint_confirm_x: f64,
    /// Worst `(pflip, aflip)` among top-4 confirmed patterns at `tick/3200`.
    pub joint_confirm_pat: (u8, u8),
    /// Worst activation phase `0..8` of scaled `FROZEN_EVEN_BUDGET` vectors (`tick/400`).
    pub even_worst_ph: usize,
    /// Worst `Error::Evens` ratio at `tick/400`, × corner `2°` cost.
    pub even_screen_x: f64,
    /// Confirmed worst `Error::Evens` ratio at `tick/3200`, × corner `2°` cost.
    pub even_cost_x: f64,
}

impl CornerMarginRow {
    /// Construct a [`Device`] using this corner's derived [`Set`] and
    /// `PRIMARY_JOINT_SHARE` / `FROZEN_EVEN_BUDGET`.
    pub fn device(&self) -> Device {
        Device {
            flavor: Flavor::Sram,
            vdd: px::PICKS[self.pick].vdd,
            set: self.set,
            joint: ba::PRIMARY_JOINT_SHARE,
            worst: self.joint_confirm_x,
            even: ba::FROZEN_EVEN_BUDGET[self.pick],
        }
    }
}

/// Build the 70 single-harmonic jobs needed by [`ms::curves`] at `ramp`:
/// trapezoid baseline, plain ideal-9 bank, and `PHASE_ERRORS` + `AMP_ERRORS`
/// across `HARMONICS = [3, 5, 7, 9]`.
pub fn curve_jobs(ramp: f64) -> Vec<(f64, Option<Error>)> {
    let mut jobs =
        Vec::with_capacity(2 + HARMONICS.len() * (PHASE_ERRORS.len() + AMP_ERRORS.len()));
    jobs.push((ramp, None));
    jobs.push((ramp, Some(Error::None)));
    for k in HARMONICS {
        jobs.extend(PHASE_ERRORS.map(|e| (ramp, Some(Error::Phase(k, e)))));
        jobs.extend(AMP_ERRORS.map(|e| (ramp, Some(Error::Amp(k, e)))));
    }
    jobs
}

/// Construct `Error::Joint` at equal `share` for `(pflip, aflip)` on `set`.
pub fn joint_err(set: Set, share: f64, pflip: u8, aflip: u8) -> Error {
    Error::Joint {
        set,
        phase: share,
        amp: share,
        pflip,
        aflip,
    }
}

/// Sort `(ratio, pat)` descending by ratio (tie-breaking on `pat`) and take top `k`.
pub fn top_joint_pats(scores: &[(f64, (u8, u8))], k: usize) -> Vec<(f64, (u8, u8))> {
    let mut v = scores.to_vec();
    v.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    v.truncate(k);
    v
}

/// Compute the `#1367` `FROZEN_EVEN_BUDGET` scaled 8-rail even vectors
/// (`[0.50, 0.45]×` at `TT 25 °C`) from `TrappedEnv` and `FROZEN_EVEN_SCALE`.
pub fn frozen_even_vectors(
    root: &Path,
    pick: usize,
    ledger: &Ledger,
) -> Result<[Even; TICKS], String> {
    let (cosim, trap) = (root.join("bank-cosim"), root.join("bank-trap"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    let mut plain = Ctx::new(&asap7::tools_dir(), &cosim, pick)?;
    kept_card(&bck::model_text(plain.bench.tools())?)?;
    (plain.after_waves, plain.steps_per_ramp, plain.threads) = (0, None, 1);
    let sw = tco::measure_corner_switch(
        plain.bench.tools(),
        &plain.bench.setup.pair.nmos,
        tc::CONTACT_OHM_FIN,
        plain.design.pick.vdd,
        25.0,
        Some(&trap),
    )?
    .sw;
    let (bank, trim, want) = if pick == 0 {
        (
            &tc::DEFAULT_BANK,
            CapTrim::new(0.25, tc::BIAS_12_PCT, tc::PREBIAS_PPM),
            CapCode::Code(255),
        )
    } else {
        (
            &tco::CORNER_SAFE_BANK,
            tco::directional_trim(286.0, 0.25, tc::BIAS_12_PCT, tc::PREBIAS_PPM),
            CapCode::Code(169),
        )
    };
    let e = recording(ledger, || {
        TrappedEnv::build(&plain, &cosim, om::CM, sw, bank, true)
    })?;
    let code = tc::pick_code(&e.trapped, bank, &e.sw, 286.0, trim);
    if code != want {
        return Err(format!("pick {pick} trap-trim code {code:?} != {want:?}"));
    }
    let pl = tc::drifted_plant(&e.trapped, 286.0, tc::PREBIAS_PPM);
    Ok(bbc::scaled(
        &e.model_evens(&pl, CapAct::new(bank, &e.sw, code)),
        ba::FROZEN_EVEN_SCALE[pick],
    ))
}

/// Run metered [`FINE_STEP`] `cell_steady::measure` jobs under `ngspice::sized`
/// across `workers` threads, checking conservation (`1e-6`) and drift (`1e-4`
/// on functional points).
pub fn measure_fine(
    b: &Bench,
    vdd: f64,
    dir: &Path,
    jobs: &[(f64, Option<Error>)],
    workers: usize,
) -> Result<Vec<(Point, Steady)>, String> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&j) = jobs.get(i) else {
                        break;
                    };
                    let t = sm::timing(vdd, j);
                    let r = ngspice::sized(FINE_CELL_BYTES, || {
                        cell_steady::measure(b, (CELL, true), dir, (&t, &t), FINE_STEP)
                    });
                    out.lock().expect("fine cell runs")[i] = Some(r);
                }
            }));
        }
    });
    out.into_inner()
        .expect("fine cell runs")
        .into_iter()
        .zip(jobs)
        .map(|(r, &(ramp, error))| {
            let s = r.expect("every fine job ran")?;
            if !s.conserved(1e-6) {
                return Err(format!("{error:?}: metered cell run not conserved"));
            }
            let drift = s.drift().ok_or("missing metered cycles for drift")?;
            if s.outcome.functional() && drift >= 1e-4 {
                return Err(format!("{error:?}: steady drift {drift:e} >= 1e-4"));
            }
            Ok((
                Point {
                    ramp,
                    error,
                    outcome: s.outcome.clone(),
                },
                s,
            ))
        })
        .collect()
}

/// Format a [`Set`] for concise logging.
pub fn fmt_set(set: &Set) -> String {
    set.iter()
        .map(|(k, p, a)| format!("k{k}:{p:.1}deg/{:.1}%", 100.0 * a))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Run or replay Part 1 across all 4 [`EXTREME_CORNERS`] × 2 picks (`8` rows).
pub fn run_corner_margins(
    root: &Path,
    ledger: &Ledger,
    check_pins: bool,
) -> [Vec<CornerMarginRow>; 2] {
    let (cosim, margin) = (root.join("bank-cosim"), root.join("steady-margins"));
    std::fs::create_dir_all(&cosim).unwrap();
    std::fs::create_dir_all(&margin).unwrap();
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv"))).unwrap();
    let evens = [
        frozen_even_vectors(root, 0, ledger).unwrap(),
        frozen_even_vectors(root, 1, ledger).unwrap(),
    ];
    let t0 = Instant::now();
    let mut rows: [Vec<CornerMarginRow>; 2] = [Vec::new(), Vec::new()];

    for (ci, &cond) in EXTREME_CORNERS.iter().enumerate() {
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond).unwrap();
        for pick in 0..2 {
            let tc0 = Instant::now();
            let (vdd, ramp) = (px::PICKS[pick].vdd, RAMPS[pick]);
            let ref3 = Error::Phase(3, 2.0);
            let fine_runs =
                measure_fine(&b, vdd, &margin, &curve_jobs(ramp), CELL_WORKERS).unwrap();
            let nom_steady = &fine_runs[1].1;
            let pts = sm::points(&fine_runs);
            let two_deg = ms::rise_of(&pts, ramp, ref3).unwrap();
            let neg_two_deg = ms::rise_of(&pts, ramp, Error::Phase(3, -2.0)).unwrap();
            let cs = ms::curves(&pts, ramp).expect("every curve point");
            let set = ms::set_at(&cs, two_deg);

            let mut screen_jobs = vec![(ramp, None), (ramp, Some(Error::None)), (ramp, Some(ref3))];
            screen_jobs.extend(
                JOINT_SCREEN_PATS
                    .iter()
                    .map(|&(pf, af)| (ramp, Some(joint_err(set, ba::PRIMARY_JOINT_SHARE, pf, af)))),
            );
            screen_jobs.extend(
                (0..TICKS).map(|a| (ramp, Some(Error::Evens(rl::rot_evens(&evens[pick], a))))),
            );
            let sr = sm::measure(&b, (vdd, false), &margin, &screen_jobs, SCREEN_STEP).unwrap();
            let spts = sm::points(&sr);
            let two400 = ms::rise_of(&spts, ramp, ref3).unwrap();
            let jscores: Vec<(f64, (u8, u8))> = JOINT_SCREEN_PATS
                .iter()
                .map(|&(pf, af)| {
                    let e = joint_err(set, ba::PRIMARY_JOINT_SHARE, pf, af);
                    (ms::rise_of(&spts, ramp, e).unwrap() / two400, (pf, af))
                })
                .collect();
            let top4 = top_joint_pats(&jscores, TOP_CONFIRM);
            let (joint_screen_x, joint_screen_pat) = top4[0];

            let erises = tg::rises_evens(&spts, ramp, &evens[pick]).unwrap();
            let (even_worst_ph, even_screen_x) = tg::worst_budget(&erises, two400);
            let worst_ev = Error::Evens(rl::rot_evens(&evens[pick], even_worst_ph));

            let mut cjobs = vec![(ramp, None), (ramp, Some(Error::None))];
            cjobs.extend(top4.iter().map(|&(_, (pf, af))| {
                (ramp, Some(joint_err(set, ba::PRIMARY_JOINT_SHARE, pf, af)))
            }));
            cjobs.push((ramp, Some(worst_ev)));
            let cr = measure_fine(&b, vdd, &margin, &cjobs, CELL_WORKERS).unwrap();
            let cpts = sm::points(&cr);
            let (joint_confirm_x, joint_confirm_pat) = top4
                .iter()
                .map(|&(_, (pf, af))| {
                    let e = joint_err(set, ba::PRIMARY_JOINT_SHARE, pf, af);
                    (ms::rise_of(&cpts, ramp, e).unwrap() / two_deg, (pf, af))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
                .unwrap();
            let even_cost_x = bm::rise(&cpts, ramp, worst_ev).unwrap() / two_deg;

            let row = CornerMarginRow {
                pick,
                corner_idx: ci,
                cond,
                nom_functional: nom_steady.outcome.functional(),
                nom_used: nom_steady.used(),
                two_deg_cost: two_deg,
                neg_two_deg_cost: neg_two_deg,
                set,
                joint_screen_x,
                joint_screen_pat,
                joint_confirm_x,
                joint_confirm_pat,
                even_worst_ph,
                even_screen_x,
                even_cost_x,
            };
            eprintln!(
                "  PART1 [{:.1}s {:.1}s] {} | {} {:>5.1}C | nom_ok={} used={:.4} | 2deg={:+.6}pt (-2deg={:+.6}pt) | set=[{}] | jt_scr={:.4}x{:?} jt_3200={:.4}x{:?} | ev_ph={} ev_scr={:.4}x ev_3200={:.4}x",
                tc0.elapsed().as_secs_f64(),
                t0.elapsed().as_secs_f64(),
                LABELS[pick],
                cond.corner,
                cond.temp,
                row.nom_functional,
                row.nom_used,
                100.0 * row.two_deg_cost,
                100.0 * row.neg_two_deg_cost,
                fmt_set(&row.set),
                row.joint_screen_x,
                row.joint_screen_pat,
                row.joint_confirm_x,
                row.joint_confirm_pat,
                row.even_worst_ph,
                row.even_screen_x,
                row.even_cost_x,
            );
            if check_pins {
                pins::assert_part1_row(&row);
            }
            rows[pick].push(row);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_g::BOUNDING_CORNERS;
    use crate::steady_key;
    use std::collections::BTreeSet;

    #[test]
    fn steady_keys_are_distinct_across_all_corners_temps_and_picks() {
        let dir = std::env::temp_dir().join(format!("corner-margins-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut keys = BTreeSet::new();
        for cond in BOUNDING_CORNERS {
            let card = format!(
                "* stand-in 7nm_{}_160803.pm\n.model nmos_sram nmos level=72 corner={}\n",
                cond.corner, cond.corner
            );
            let tl = bck::sample_tools(&dir, cond.corner, &card, b"stand-in osdi");
            let b = bck::sample_bench(
                &dir,
                cond.corner,
                Flavor::Sram,
                (cond.corner, cond.temp),
                (0.0003, -0.0081),
                &tl,
            );
            let bkey = steady_key::bench_key(&b);
            let model = bck::model_text(b.tools()).unwrap();
            for (pick, &ramp) in RAMPS.iter().enumerate() {
                let t = sm::timing(px::PICKS[pick].vdd, (ramp, Some(Error::None)));
                let k = steady_key::key(&bkey, (CELL, true), (&t, &t), FINE_STEP, &model);
                assert!(k.contains(&format!("SRAM {} C ", cond.temp)), "{k}");
                assert!(keys.insert(k), "duplicate key for pick {pick} {cond:?}");
            }
        }
        assert_eq!(keys.len(), BOUNDING_CORNERS.len() * 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn curve_jobs_and_top_joint_pats_invariants() {
        let jobs = curve_jobs(RAMPS[0]);
        assert_eq!(jobs.len(), 70);
        assert_eq!(jobs[0], (RAMPS[0], None));
        assert_eq!(jobs[1], (RAMPS[0], Some(Error::None)));
        assert_eq!(JOINT_SCREEN_PATS.len(), 16);
        let uniq: BTreeSet<(u8, u8)> = JOINT_SCREEN_PATS.into_iter().collect();
        assert_eq!(uniq.len(), 16);
        assert!(uniq.contains(&(3, 9)) && uniq.contains(&(0, 0)));
        let top = top_joint_pats(
            &[(0.5, (0, 0)), (0.9, (3, 9)), (0.9, (1, 9)), (0.2, (15, 15))],
            2,
        );
        assert_eq!(top, vec![(0.9, (1, 9)), (0.9, (3, 9))]);
    }
}
