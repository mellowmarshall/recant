//! Issue #1537 (Refs #586) Part 3C: Live `ngspice 45.2` `6,144`-cycle slow-loop
//! relock/hold runner (`GUARDED_070` / `GUARDED_060`) on bounding PVT corners
//! (`SS −40 °C`, `FF 125 °C`) under both corner-matched `τ` and TT-controller
//! mismatch.
//!
//! **Modeling scope:** simulates the passive 1-rail BVD resonator bank loaded
//! by a linear series `R–C` rail at corner time constant `τ(cond)` (no active
//! 8-phase transistor block or even traps). Every run is judged honestly against
//! both frozen `TT` margins (`SRAM_070` / `SRAM_060`) and Part 1's corner
//! margins at `PRIMARY_JOINT_SHARE = 0.15`.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank::Design;
use crate::bank_anchor::share_stats;
use crate::bank_corner_margins::LABELS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, CtrlMode, LOOP, RELOCK_CYCLES, TAIL_CYCLES, UNSEEN_SEEDS, bounding_cases,
    corner_device, design_for_tau, turned_law, unseen_seed,
};
use crate::bank_cosim as bc;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::{Law, tail};
use crate::bank_settle::{Schedule, Stepper, guarded_for};
use crate::bank_slow::{Acc, Slow, State};
use crate::bank_slow_run::{self as sr, Case, Looped, Plant};
use crate::bank_slow_segment::{SEGMENT, segment, stored_card};
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// One live `ngspice 45.2` slow-loop bounding case specification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveRelockCase {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`].
    pub corner_idx: usize,
    /// Controller mode (`CornerMatched` or `TtMismatch`).
    pub mode: CtrlMode,
    /// Disturbance case (`trim +0.06%` or `drift -286 ppm`).
    pub case: Case,
    /// Temperature-reading feed-forward error (`±READING_ERROR`).
    pub ff_err: f64,
    /// Unseen seed index (`15`, `16`, or `17`).
    pub seed_idx: usize,
}

/// One evaluated live `ngspice 45.2` slow-loop bounding run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveRelockResult {
    /// Input specification.
    pub spec: LiveRelockCase,
    /// First held cycle (`Looped::held`).
    pub held: Option<usize>,
    /// Judgment on frozen `TT` margins: `(within, longest, relock_ok, max_share, band_1st_fails)`.
    pub tt: (usize, usize, bool, f64, usize),
    /// Judgment on Part 1 corner margins: `(within, longest, relock_ok, max_share, band_1st_fails)`.
    pub corner: (usize, usize, bool, f64, usize),
}

/// Bounding extreme-corner indices into [`EXTREME_CORNERS`] for live `ngspice 45.2`
/// slow-loop validation: `0` (`SS −40 °C`, slowest `τ`) and `3` (`FF 125 °C`,
/// fastest `τ` and worst `1 MHz` hot corner-margin shrinkage).
pub const LIVE_BOUNDING_CORNERS: [usize; 2] = [0, 3];

/// Live `ngspice 45.2` slow-loop runner supporting distinct controller
/// `(d_ctrl, tau_ctrl)` vs physical SPICE plant `p`. Delegates to
/// [`sr::run_held`] when controller and plant match.
pub fn run_held_mismatched(
    (d_ctrl, tau_ctrl): (&Design, f64),
    p: &Plant,
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
    dir: &Path,
) -> Result<Looped, String> {
    if d_ctrl == p.design && (tau_ctrl - p.tau).abs() == 0.0 {
        return sr::run_held(p, c, (s, law, hold), (cycles, seed), dir);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !s.m.is_multiple_of(SEGMENT) || !cycles.is_multiple_of(s.m) {
        return Err(format!("{cycles} cycles, M {}, segments {SEGMENT}", s.m));
    }
    let start = law.start(d_ctrl, tau_ctrl, c);
    let deltas = law.steps(s, d_ctrl, tau_ctrl, c);
    let mut st = State::new(&start);
    let mut drive = start.clone();
    let mut drives = vec![start];
    let mut acc = Acc::default();
    let mut sched = Stepper::new(*hold);
    let mut state: Option<Vec<(String, f64)>> = None;
    let mut all = Vec::new();
    let card = stored_card(p)?;
    for first in (0..cycles).step_by(SEGMENT) {
        let (got, end) = segment(p, c, &drive, (first, state.as_deref()), (&card, dir))?;
        for (i, y) in got.iter().enumerate() {
            let n = first + i;
            for (j, v) in y.strobed.iter().enumerate() {
                let dec = s.decide(d_ctrl, seed, n, j, *v);
                s.count(d_ctrl, &mut acc, n, j, dec);
            }
            if (n + 1) % s.m == 0 {
                drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &deltas));
                drives.push(drive.clone());
                acc = Acc::default();
            }
        }
        all.extend(got);
        state = Some(end);
    }
    Ok(Looped {
        cycles: all,
        drives,
        held: sched.held,
    })
}

/// Build the symmetric 32-run live `ngspice 45.2` (`6,144`-cycle) slow-loop
/// validation matrix across both picks (`0: 10 MHz`, `1: 1 MHz`) and both
/// [`LIVE_BOUNDING_CORNERS`] (`SS −40 °C`, `FF 125 °C`):
/// - `CornerMatched` (5 runs/corner-pick): `trim +0.06% (s15)`, `−286 ppm +25% (s15..17)`,
///   and `−286 ppm −25% (s15)`.
/// - `TtMismatch` (3 runs/corner-pick): `trim +0.06% (s16)`, `−286 ppm +25% (s15)`,
///   and `−286 ppm −25% (s17)`.
pub fn live_relock_matrix() -> Vec<LiveRelockCase> {
    let bc = bounding_cases();
    let mut specs = Vec::with_capacity(32);
    for pick in 0..2 {
        for corner_idx in LIVE_BOUNDING_CORNERS {
            specs.push(LiveRelockCase {
                pick,
                corner_idx,
                mode: CtrlMode::CornerMatched,
                case: bc[0].0,
                ff_err: bc[0].1,
                seed_idx: UNSEEN_SEEDS[0],
            });
            for seed_idx in UNSEEN_SEEDS {
                specs.push(LiveRelockCase {
                    pick,
                    corner_idx,
                    mode: CtrlMode::CornerMatched,
                    case: bc[1].0,
                    ff_err: bc[1].1,
                    seed_idx,
                });
            }
            specs.push(LiveRelockCase {
                pick,
                corner_idx,
                mode: CtrlMode::CornerMatched,
                case: bc[2].0,
                ff_err: bc[2].1,
                seed_idx: UNSEEN_SEEDS[0],
            });
            for (ci, seed_idx) in [
                (0, UNSEEN_SEEDS[1]),
                (1, UNSEEN_SEEDS[0]),
                (2, UNSEEN_SEEDS[2]),
            ] {
                specs.push(LiveRelockCase {
                    pick,
                    corner_idx,
                    mode: CtrlMode::TtMismatch,
                    case: bc[ci].0,
                    ff_err: bc[ci].1,
                    seed_idx,
                });
            }
        }
    }
    specs
}

/// Run or replay a list of live `ngspice 45.2` `6,144`-cycle bounding slow-loop
/// cases against `root/bank-slow`, returning per-run results judged on BOTH
/// frozen `TT` margins and Part 1 corner margins.
pub fn run_live_relock_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    specs: &[LiveRelockCase],
    workers: usize,
) -> Result<Vec<LiveRelockResult>, String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&slow_dir).map_err(|e| format!("{}: {e}", slow_dir.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let benches: Vec<crate::s2lal_sweep::Bench> = EXTREME_CORNERS
        .iter()
        .map(|&c| vf::bench(&tools, &mut cache, Flavor::Sram, c))
        .collect::<Result<_, _>>()?;
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let timings = [bc::timing(&px::PICKS[0]), bc::timing(&px::PICKS[1])];
    let t0 = Instant::now();
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<LiveRelockResult, String>>>> =
        Mutex::new((0..specs.len()).map(|_| None).collect());

    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&sp) = specs.get(i) else {
                        break;
                    };
                    let tr0 = Instant::now();
                    let cond = EXTREME_CORNERS[sp.corner_idx];
                    let b = &benches[sp.corner_idx];
                    let tau_tt = taus[sp.pick][0].tau_s;
                    let tau_c = taus[sp.pick][sp.corner_idx + 1].tau_s;
                    let (d_ctrl, tau_ctrl, d_plant, tau_plant) = match sp.mode {
                        CtrlMode::CornerMatched => {
                            let d = design_for_tau(sp.pick, tau_c);
                            (d.clone(), tau_c, d, tau_c)
                        }
                        CtrlMode::TtMismatch => {
                            let d = design_for_tau(sp.pick, tau_tt);
                            (d.clone(), tau_tt, d, tau_c)
                        }
                    };
                    let l = turned_law(sp.ff_err);
                    let sd = unseen_seed(&sp.case, &LOOP, &l, sp.seed_idx);
                    let sched = guarded_for(&d_ctrl);
                    let plant = Plant {
                        tools: b.tools(),
                        temp: cond.temp,
                        design: &d_plant,
                        timing: &timings[sp.pick],
                        ph: bc::PHASE,
                        tau: tau_plant,
                    };
                    let res = run_held_mismatched(
                        (&d_ctrl, tau_ctrl),
                        &plant,
                        &sp.case,
                        (&LOOP, &l, &sched),
                        (RELOCK_CYCLES, sd),
                        &slow_dir,
                    )
                    .map(|lo| {
                        let cdev = corner_device(sp.pick, corner_sets[sp.pick][sp.corner_idx]);
                        let judge = |dev: &Device| {
                            let t = tail(&d_plant, &lo.cycles, LOOP.m, dev);
                            let ss = share_stats(&d_plant, &lo.cycles, dev, TAIL_CYCLES);
                            (
                                t.within,
                                t.longest,
                                t.lock.is_some_and(|x| x.1 == 0),
                                ss.max_share,
                                ss.band_1st_fails,
                            )
                        };
                        let r = LiveRelockResult {
                            spec: sp,
                            held: lo.held,
                            tt: judge(&tt_devs[sp.pick]),
                            corner: judge(&cdev),
                        };
                        eprintln!(
                            "  PART3 [{:02}/{} {:.1}s {:.1}s] {} | {} {:>5.1}C {:<11} | {} ff={:+.2} s{} | held={:?} | TT=({}/1024 l={} rel={} ms={:.4} b1={}) | COR=({}/1024 l={} rel={} ms={:.4} b1={})",
                            i + 1,
                            specs.len(),
                            tr0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            LABELS[sp.pick],
                            cond.corner,
                            cond.temp,
                            sp.mode.tag(),
                            sp.case.name,
                            sp.ff_err,
                            sp.seed_idx,
                            r.held,
                            r.tt.0,
                            r.tt.1,
                            r.tt.2,
                            r.tt.3,
                            r.tt.4,
                            r.corner.0,
                            r.corner.1,
                            r.corner.2,
                            r.corner.3,
                            r.corner.4,
                        );
                        r
                    });
                    out.lock().unwrap()[i] = Some(res);
                }
            }));
        }
    });
    out.into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_card_key as bck;
    use crate::bank_corner_g::BOUNDING_CORNERS;
    use crate::bank_cosim_deck::{self as deck, Rail};
    use crate::bank_slow_run::CASES;
    use crate::bank_slow_segment as seg;
    use std::collections::BTreeSet;

    #[test]
    fn slow_segment_keys_are_distinct_across_corners_temps_and_taus() {
        let dir = std::env::temp_dir().join(format!("corner-relock-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut keys = BTreeSet::new();
        for cond in BOUNDING_CORNERS {
            let card = format!(
                "* stand-in 7nm_{}_160803.pm\n.model nmos_sram nmos level=72 corner={}\n",
                cond.corner, cond.corner
            );
            let tl = bck::sample_tools(&dir, cond.corner, &card, b"stand-in osdi");
            let model = bck::model_text(&tl).unwrap();
            for pick in 0..2 {
                for tau in [1e-11, 4e-11] {
                    let d = design_for_tau(pick, tau);
                    let t = bc::timing(&px::PICKS[pick]);
                    let s = sr::split(tau, CASES[2].offset);
                    let plant = d.shifted(CASES[2].drift_ppm);
                    let j = sr::nominal(&d, tau);
                    let rail = Rail {
                        ph: bc::PHASE,
                        split: &s,
                        drive: deck::sines(&plant, &t, bc::PHASE, &j),
                        even: None,
                    };
                    let body = format!("Vph{0} ph{0} 0 0\n", bc::PHASE);
                    let dk = deck::deck(&body, &plant, &t, &[rail]).unwrap();
                    let p = Plant {
                        tools: &tl,
                        temp: cond.temp,
                        design: &d,
                        timing: &t,
                        ph: bc::PHASE,
                        tau,
                    };
                    let path = seg::card_stored(&p, &CASES[2], &dk, &model, &dir);
                    assert!(
                        keys.insert(path),
                        "duplicate slow key for pick {pick} {cond:?} tau={tau}"
                    );
                }
            }
        }
        assert_eq!(keys.len(), BOUNDING_CORNERS.len() * 2 * 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
