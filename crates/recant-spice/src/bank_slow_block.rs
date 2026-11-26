//! The slow loop on the real 8-phase block (issue #716, Criterion 3 part 1
//! of #586 / #295 → #23; the segments: [`crate::bank_slow_block_seg`]):
//! #370's slow sign-LMS loop ([`crate::bank_slow`]) on every one of the
//! eight banked rails of #295's 8-phase co-simulation
//! ([`crate::bank_phases`]), in place of [`crate::bank_slow_run`]'s single
//! rail with #18's R–C load. Each phase has its own comparators, counters,
//! integral drive and guarded hold ([`crate::bank_settle::guarded_for`],
//! the pick's promoted one); the drives are fixed for `M` cycles at a time
//! and every update is made in Rust between ngspice segments.
//!
//! **The start.** Every rail starts at its target wave with its settled
//! drive for the pattern's measured mean block current
//! ([`crate::bank_phases::rails`]): the real block's disturbance is what
//! that drive leaves out (the pattern's cycle-to-cycle current, the cells'
//! own harmonics past the mean, the coupling of the rails through the
//! block).
//!
//! **The account.** Every cycle of every phase is judged against #18's
//! margins and the pick's derived ones ([`crate::bank_slow_run::locked`]);
//! [`exits`] counts the cycles out and the exits (a cycle out after a cycle
//! in; the run starts in). [`energy`] is the loops' own energy at the
//! cadence `M` ([`crate::bank_slow_cost`]) with η of the eight rails
//! (#304's drivers, [`crate::bank_phases::of_rails`]) with each phase's
//! #18 controller replaced by its loop.
//!
//! **A switched ballast** ([`Plant::ballast`], issue #724,
//! [`crate::bank_ballast`]): every rail's rest is reduced by its swing and
//! the switched groups run in every segment's deck; a restart carries their
//! nodes ([`Jump::ballast`]) and the run keeps their meters
//! ([`Looped::ballast`]). Without one the run is #716's.

use crate::bank::Design;
use crate::bank_ballast::FinBallast;
use crate::bank_ballast_deck::{self as bbd, BalCycle};
use crate::bank_cosim::{self as bc, CoCycle, Drive, Pattern};
use crate::bank_cosim_coupled::Banked;
use crate::bank_cosim_jobs::{Block, Ctx};
use crate::bank_cosim_run::Eta;
use crate::bank_phases::{self as phases, Drivers};
use crate::bank_relock::Law;
use crate::bank_settle::{Stepper, guarded_for};
use crate::bank_slow::{Acc, STROBES, Slow, State};
use crate::bank_slow_block_seg::{self as seg, Meta, PhaseCycle, SEGMENT};
use crate::bank_slow_cost::{self as cost, Cost};
use crate::bank_slow_run::{Case, locked};
use crate::lal2_chain_logic::Logic;
use std::ops::Range;
use std::path::Path;

/// The case the loop's law reads on the block: no drift, no trim offset
/// (the disturbance is the block's own).
pub const BLOCK: Case = Case {
    name: "8-phase block",
    offset: 0.0,
    drift_ppm: 0.0,
};

/// What a run shares: the pick's runs, the pattern and the eight rails.
pub struct Plant<'a> {
    /// The pick's runs (bench, wires, timing, bank).
    pub cx: &'a Ctx,
    /// The pattern.
    pub pattern: Pattern,
    /// The eight rails (phase order), each with its starting drive.
    pub rails: Vec<Banked>,
    /// A switched ballast on every rail, if any.
    pub ballast: Option<FinBallast>,
}

impl<'a> Plant<'a> {
    /// The plant of pattern `p` from the block runs `blocks`.
    pub fn new(cx: &'a Ctx, blocks: &[Block], p: Pattern) -> Result<Plant<'a>, String> {
        let rails = phases::rails(&cx.design, blocks, p, cx.stage.tau)?;
        Ok(Plant {
            cx,
            pattern: p,
            rails,
            ballast: None,
        })
    }
}

/// A restart's continuity: the largest jump from the last segment's end to
/// this one's first point, V, over the bank states and the block nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jump {
    /// Over the bank states.
    pub bank: f64,
    /// Over the block nodes.
    pub block: f64,
    /// Over a ballast's nodes (0 without).
    pub ballast: f64,
}

/// One segment of a run.
#[derive(Debug, Clone, PartialEq)]
pub struct SegRun {
    /// Its first cycle.
    pub first: usize,
    /// Its run's cost (as run, also when read from the store).
    pub meta: Meta,
    /// Read from the store.
    pub cached: bool,
    /// Its restart (none for the first).
    pub jump: Option<Jump>,
    /// Its block's logic, with [`Ctx::check_logic`] (issue #754).
    pub logic: Option<Logic>,
}

/// A run.
#[derive(Debug, Clone)]
pub struct Looped {
    /// Per phase, per cycle from cycle 0.
    pub cycles: Vec<Vec<PhaseCycle>>,
    /// Per phase, the drive of each interval (the first: the start).
    pub drives: Vec<Vec<Drive>>,
    /// Per phase, the end cycle of the first held update.
    pub held: Vec<Option<usize>>,
    /// The segments.
    pub segments: Vec<SegRun>,
    /// Per phase, a ballast's cycles from cycle 0 (none without).
    pub ballast: Vec<Vec<BalCycle>>,
}

/// The noise seed of phase `ph` of a run of seed `seed`.
pub fn phase_seed(seed: u64, ph: usize) -> u64 {
    seed ^ ((ph as u64 + 1) << 56)
}

/// The largest `|a − b|` over the nodes of `names` in two states.
fn jump(a: &seg::State, b: &seg::State, names: &[String]) -> f64 {
    a.iter()
        .zip(b)
        .filter(|(x, _)| names.contains(&x.0))
        .map(|(x, y)| (x.1 - y.1).abs())
        .fold(0.0, f64::max)
}

/// A restart's continuity jump from `prev` to `start` split across bank,
/// block and ballast node names.
pub(crate) fn restart_jump(
    prev: &seg::State,
    start: &seg::State,
    bank: &[String],
    held: &[String],
) -> Jump {
    let block: Vec<String> = prev
        .iter()
        .map(|x| x.0.clone())
        .filter(|x| !bank.contains(x) && !held.contains(x))
        .collect();
    Jump {
        bank: jump(prev, start, bank),
        block: jump(prev, start, &block),
        ballast: jump(prev, start, held),
    }
}

/// Check a run's lengths: `cycles` a multiple of `M`, `M` of [`SEGMENT`].
pub fn check(s: &Slow, cycles: usize) -> Result<(), String> {
    if s.m == 0 || !s.m.is_multiple_of(SEGMENT) || !cycles.is_multiple_of(s.m) {
        return Err(format!("{cycles} cycles, M {}, segments {SEGMENT}", s.m));
    }
    Ok(())
}

/// The slow loop `s` under `law`'s steps and the pick's guarded hold over
/// `cycles` cycles on plant `p`, through the store `dir`; `seed` draws the
/// comparators' noise.
pub fn run(
    p: &Plant,
    (s, law): (&Slow, &Law),
    (cycles, seed): (usize, u64),
    dir: &Path,
) -> Result<Looped, String> {
    run_progress(p, (s, law), (cycles, seed), dir, |_| {})
}

/// A run's progress after one segment (issue #729: a long run's live
/// status).
pub struct Progress<'a> {
    /// The segment's index.
    pub index: usize,
    /// Its cycles.
    pub cycles: Range<usize>,
    /// The segment.
    pub seg: &'a SegRun,
    /// Per phase, every cycle so far.
    pub all: &'a [Vec<PhaseCycle>],
    /// Per phase, the end cycle of the first held update so far.
    pub held: Vec<Option<usize>>,
}

/// [`run`], calling `on_seg` after every segment.
pub fn run_progress<F: FnMut(&Progress)>(
    p: &Plant,
    (s, law): (&Slow, &Law),
    (cycles, seed): (usize, u64),
    dir: &Path,
    mut on_seg: F,
) -> Result<Looped, String> {
    check(s, cycles)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (cx, d) = (p.cx, &p.cx.design);
    let deltas = law.steps(s, d, cx.stage.tau, &BLOCK);
    let n = p.rails.len();
    let bal = p.ballast.as_ref();
    let mut rails = match bal {
        Some(fb) => fb.rails(d, &p.rails)?,
        None => p.rails.clone(),
    };
    let held = bal.map_or(Vec::new(), |fb| bbd::ballast_states(&rails, fb));
    let mut st: Vec<State> = rails.iter().map(|r| State::new(&r.drive)).collect();
    let mut acc = vec![Acc::default(); n];
    let mut sched: Vec<Stepper> = (0..n).map(|_| Stepper::new(guarded_for(d))).collect();
    let mut drives: Vec<Vec<Drive>> = rails.iter().map(|r| vec![r.drive.clone()]).collect();
    let mut all: Vec<Vec<PhaseCycle>> = vec![Vec::new(); n];
    let mut segments = Vec::new();
    let mut ballast: Vec<Vec<BalCycle>> = vec![Vec::new(); if bal.is_some() { n } else { 0 }];
    let bank = seg::bank_states(d, &rails);
    let model = crate::bank_card_key::model_text(cx.bench.tools())?;
    let mut state: Option<seg::State> = None;
    for first in (0..cycles).step_by(SEGMENT) {
        let at = (p.pattern, first, cycles);
        let (got, bals, cached, logic) =
            seg::segment(cx, &rails, at, state.as_ref(), (&model, dir), bal)?;
        let jump = state
            .as_ref()
            .map(|e| restart_jump(e, &got.start, &bank, &held));
        for c in first..first + SEGMENT {
            for (k, r) in rails.iter_mut().enumerate() {
                let y = &got.cycles[k][c - first];
                let sd = phase_seed(seed, r.ph);
                for (j, v) in y.strobed.iter().enumerate() {
                    let dec = s.decide(d, sd, c, j, *v);
                    s.count(d, &mut acc[k], c, j, dec);
                }
                if (c + 1) % s.m == 0 {
                    let step = sched[k].at(c, &acc[k], &deltas);
                    r.drive = s.update_by(&mut st[k], &acc[k], &step);
                    drives[k].push(r.drive.clone());
                    acc[k] = Acc::default();
                }
            }
        }
        for (a, c) in all.iter_mut().zip(got.cycles) {
            a.extend(c);
        }
        for (a, c) in ballast.iter_mut().zip(bals) {
            a.extend(c);
        }
        segments.push(SegRun {
            first,
            meta: got.meta,
            cached,
            jump,
            logic,
        });
        on_seg(&Progress {
            index: segments.len() - 1,
            cycles: first..first + SEGMENT,
            seg: &segments[segments.len() - 1],
            all: &all,
            held: sched.iter().map(|x| x.held).collect(),
        });
        state = Some(got.end);
    }
    Ok(Looped {
        cycles: all,
        drives,
        held: sched.iter().map(|x| x.held).collect(),
        segments,
        ballast,
    })
}

/// Margin exits over a range of cycles: per phase, the cycles out and the
/// exits (module notes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exits {
    /// Per phase, the cycles out of the margins.
    pub out: Vec<usize>,
    /// Per phase, the exits.
    pub exits: Vec<usize>,
}

impl Exits {
    /// Every phase's exits.
    pub fn total(&self) -> usize {
        self.exits.iter().sum()
    }

    /// Every phase's cycles out.
    pub fn total_out(&self) -> usize {
        self.out.iter().sum()
    }
}

/// [`Exits`] of `cycles` over the cycles `range` (`derived`: the pick's
/// derived margins; else #18's).
pub fn exits(d: &Design, cycles: &[Vec<PhaseCycle>], range: Range<usize>, derived: bool) -> Exits {
    let (mut out, mut ex) = (Vec::new(), Vec::new());
    for c in cycles {
        let ok = |n: usize| locked(d, &c[n].cycle(), derived);
        let mut was = range.start == 0 || ok(range.start - 1);
        let (mut o, mut e) = (0, 0);
        for n in range.clone() {
            let now = ok(n);
            o += usize::from(!now);
            e += usize::from(was && !now);
            was = now;
        }
        out.push(o);
        ex.push(e);
    }
    Exits { out, exits: ex }
}

/// The worst harmonic errors of one phase's cycles: the largest
/// `|amplitude|` (fraction) and `|phase|` (degrees) with their harmonics,
/// and the largest in-band wave error (fraction of `Vdd`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worst {
    /// Amplitude, harmonic.
    pub amp: (f64, usize),
    /// Phase, harmonic.
    pub deg: (f64, usize),
    /// In-band wave error.
    pub band: f64,
}

/// [`Worst`] of `c`.
pub fn worst(d: &Design, c: &[PhaseCycle]) -> Worst {
    let mut w = Worst {
        amp: (0.0, 0),
        deg: (0.0, 0),
        band: 0.0,
    };
    for y in c {
        for (k, a, p) in bc::errors(d, &y.co.v) {
            if a.abs() > w.amp.0 {
                w.amp = (a.abs(), k);
            }
            if p.abs() > w.deg.0 {
                w.deg = (p.abs(), k);
            }
        }
        w.band = w.band.max(y.co.band);
    }
    w
}

/// The loops' energy over a run (each a (low, high) range of
/// [`Cost`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Energy {
    /// One phase's loop per cycle at the cadence `M`, J.
    pub per_cycle: (f64, f64),
    /// The updates made, over every phase.
    pub updates: usize,
    /// Every phase's loop over the run, as made, J.
    pub total: (f64, f64),
    /// The eight rails' open account with #18's controller per phase.
    pub open: Eta,
    /// η at the driver's two efficiencies with each controller replaced by
    /// its loop, at the low and at the high loop energy.
    pub eta: [[f64; 2]; 2],
}

/// [`Energy`] of loop `s` at costs `c` over `cycles` with `updates` made.
pub fn energy(
    d: &Design,
    (s, c): (&Slow, &Cost),
    cycles: &[Vec<PhaseCycle>],
    updates: usize,
) -> Energy {
    let per_cycle = c.per_cycle(s);
    let n: usize = cycles.iter().map(Vec::len).sum();
    let each = |cmp: f64, cnt: f64, step: f64| {
        n as f64 * (STROBES as f64 * cmp / c.every as f64 + cnt) + updates as f64 * step
    };
    let total = (
        each(c.comparison.0, c.counters.0, c.step.0),
        each(c.comparison.1, c.counters.1, c.step.1),
    );
    let co: Vec<Vec<CoCycle>> = cycles
        .iter()
        .map(|x| x.iter().map(|y| y.co.clone()).collect())
        .collect();
    let open = phases::of_rails(d, &co, Drivers::Each);
    let eta = [
        cost::eta(d, &open, per_cycle.0),
        cost::eta(d, &open, per_cycle.1),
    ];
    Energy {
        per_cycle,
        updates,
        total,
        open,
        eta,
    }
}

/// Worst per-(phase, harmonic) harmonic step across a segment boundary
/// (`at - 1` → `at`) compared against that same (phase, harmonic)'s largest
/// interior cycle-to-cycle step in the two flanking segments (`at - SEGMENT`
/// .. `at - 1` and `at` .. `at + SEGMENT - 1`). Checks waveform continuity
/// beyond `.ic` node matching (which ngspice enforces at `t = 0`), without
/// letting a large drift on one phase mask a step on a quiet phase or letting
/// one quiet pair of random-data cycles inflate the ratio. Phase differences
/// are wrapped to `(-180°, 180°]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seam {
    /// Worst `|Δamp| / max(ref, 1e-6)` ratio across all (phase, harmonic).
    pub amp_ratio: f64,
    /// `(|Δamp|, flanking interior max)` at that worst amplitude ratio.
    pub amp: (f64, f64),
    /// Worst `|Δphase| / max(ref, 1e-4)` ratio across all (phase, harmonic).
    pub deg_ratio: f64,
    /// `(|Δphase|, flanking interior max)` in degrees at that worst phase ratio.
    pub deg: (f64, f64),
}

fn wrap180(mut d: f64) -> f64 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    d.abs()
}

/// [`Seam`] across `at - 1 -> at` evaluated over flanking cycles `lo..hi`.
pub(crate) fn seam_span(
    d: &Design,
    cycles: &[Vec<PhaseCycle>],
    at: usize,
    lo: usize,
    hi: usize,
) -> Seam {
    let mut s = Seam {
        amp_ratio: 0.0,
        amp: (0.0, 0.0),
        deg_ratio: 0.0,
        deg: (0.0, 0.0),
    };
    let mid = at - lo;
    for c in cycles {
        let hi = hi.min(c.len());
        let es: Vec<Vec<(usize, f64, f64)>> = (lo..hi).map(|i| bc::errors(d, &c[i].co.v)).collect();
        for h in 0..es[0].len() {
            let da = (es[mid][h].1 - es[mid - 1][h].1).abs();
            let dp = wrap180(es[mid][h].2 - es[mid - 1][h].2);
            let mut da_ref = 0.0f64;
            let mut dp_ref = 0.0f64;
            for i in 1..es.len() {
                if i == mid {
                    continue;
                }
                da_ref = da_ref.max((es[i][h].1 - es[i - 1][h].1).abs());
                dp_ref = dp_ref.max(wrap180(es[i][h].2 - es[i - 1][h].2));
            }
            let ar = if da == 0.0 {
                0.0
            } else {
                da / da_ref.max(1e-6)
            };
            if ar > s.amp_ratio {
                s.amp_ratio = ar;
                s.amp = (da, da_ref);
            }
            let pr = if dp == 0.0 {
                0.0
            } else {
                dp / dp_ref.max(1e-4)
            };
            if pr > s.deg_ratio {
                s.deg_ratio = pr;
                s.deg = (dp, dp_ref);
            }
        }
    }
    s
}

/// [`Seam`] continuity across segment boundary `at` (`None` when `at < 2` or
/// `at + 1 >= len` for any phase).
pub fn seam(d: &Design, cycles: &[Vec<PhaseCycle>], at: usize) -> Option<Seam> {
    if at < 2 || cycles.is_empty() || cycles.iter().any(|c| at + 1 >= c.len()) {
        return None;
    }
    let lo = at.saturating_sub(SEGMENT);
    Some(seam_span(d, cycles, at, lo, at + SEGMENT))
}
