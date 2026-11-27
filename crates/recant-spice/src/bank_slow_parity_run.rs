//! Gate 3c's opt-in parity-mode run (issue #774, Law (b), S2; the
//! controller: [`crate::bank_slow_parity`]): Gate 3's coupled run on the
//! rotated block with #370's per-rail update replaced by
//! [`ParityCtl`].
//!
//! **Segments** ([`plan`]). Cycles `0 .. 32` are the default 16-cycle
//! segments ([`Plant::cx`], no leg: the same store keys as Gate 3's run,
//! so they read its stored seg 0 and seg 1). From cycle 32 every segment
//! is [`LEG_8`]'s 8 cycles on a second context (`cx8`, the same context
//! with [`Ctx::leg`] set), each restarted from the last one's end state,
//! so every [`MC`]-cycle common step reaches the deck.
//!
//! **Updates.** Each cycle's strobes are decided and counted as Gate 3's
//! run does them ([`crate::bank_slow_block::run`]). At the end of cycle
//! `c ≥ 32` with `c mod 32 ∈ {7, 15, 23}` the controller takes a common
//! step ([`ParityCtl::sub_window`]); at `c mod 32 = 31` its window
//! ([`ParityCtl::window`], the hold scale from [`hold_scale`]). Each
//! update sets every rail's drive to its start drive moved by
//! [`ParityCtl::drive`] ([`apply`]) and is logged ([`Update`]).

use crate::bank::{Cx, Design};
use crate::bank_ballast_deck::{self as bbd, BalCycle};
use crate::bank_cosim::Drive;
use crate::bank_cosim_jobs::Ctx;
use crate::bank_cosim_rot::LEG_8;
use crate::bank_g3_pass2b as pb;
use crate::bank_g3_replay_mc::ODD;
use crate::bank_settle::{Stepper, guarded_for};
use crate::bank_slow::{Acc, Slow};
use crate::bank_slow_block::{Looped, Plant, Seam, SegRun, phase_seed, restart_jump, seam_span};
use crate::bank_slow_block_seg::{self as seg, PhaseCycle, SEGMENT};
use crate::bank_slow_parity::{Law, M, MC, ParityCtl, Row, apply, hold_scale, row};
use std::fmt::Write as _;
use std::path::Path;

/// One controller update: after cycle `cycle`, a window's (else a common
/// step's), the state and every rail's drive.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// The cycle it ends.
    pub cycle: usize,
    /// A window's update (else a common step).
    pub window: bool,
    /// Per parity, the DC counts it read (summed over the group).
    pub sums: [f64; 2],
    /// The controller after it.
    pub ctl: ParityCtl,
    /// Per rail, the drive after it ([`ParityCtl::drive`]).
    pub a: [Row; 8],
}

/// A parity-mode run: Gate 3's run record and the controller's log.
#[derive(Debug, Clone)]
pub struct ParityRun {
    /// The run (per update, each rail's drive in `drives`).
    pub looped: Looped,
    /// Every update.
    pub log: Vec<Update>,
    /// Per rail, the hold stepper's (updates held, holds or quiet
    /// latches ended) at the run's end ([`Stepper::counts`]).
    pub holds: Vec<(usize, usize)>,
}

/// The segments `(first, cycles)` of a run of `total` cycles (module
/// notes): a multiple of [`M`], at least one window.
pub fn plan(total: usize) -> Result<Vec<(usize, usize)>, String> {
    if total < M || !total.is_multiple_of(M) {
        return Err(format!("{total} cycles: not a multiple of {M}"));
    }
    let head = (0..M).step_by(SEGMENT).map(|f| (f, SEGMENT));
    let tail = (M..total).step_by(LEG_8.cycles).map(|f| (f, LEG_8.cycles));
    Ok(head.chain(tail).collect())
}

/// Whether cycle `c`'s end takes a common step inside a window.
pub fn sub_step(c: usize) -> bool {
    c >= M && c % MC == MC - 1 && !(c + 1).is_multiple_of(M)
}

/// The parity-mode run of `total` cycles on plant `p` (`p.cx`: no leg;
/// `cx8`: the same with [`LEG_8`]) under the loop `s`'s comparators and
/// the law's steps `steps` ([`crate::bank_relock::Law::steps`]), seed
/// `seed`, through the store `dir`. Segments before cycle `refuse_below`
/// must be store hits (their runs refused). `on_seg` sees each segment
/// with every cycle so far.
pub fn run<F: FnMut(&SegRun, &[Vec<PhaseCycle>])>(
    p: &Plant,
    cx8: &Ctx,
    (s, steps): (&Slow, &(f64, Vec<Cx>)),
    (total, seed, refuse_below): (usize, u64, usize),
    dir: &Path,
    mut on_seg: F,
) -> Result<ParityRun, String> {
    let segs = plan(total)?;
    if p.cx.leg.is_some()
        || cx8.leg != Some(LEG_8)
        || !(p.cx.rot4 && cx8.rot4)
        || cx8.design != p.cx.design
        || cx8.uic_restart != p.cx.uic_restart
        || cx8.check_logic != p.cx.check_logic
        || s.m != M
    {
        return Err(
            "contexts: rot4, no leg and LEG_8 with matching design/uic_restart/check_logic; the loop's M must be 32"
                .into(),
        );
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let d = &p.cx.design;
    let bal = p.ballast.as_ref();
    let mut rails = match bal {
        Some(fb) => fb.rails(d, &p.rails)?,
        None => p.rails.clone(),
    };
    let start: Vec<Drive> = rails.iter().map(|r| r.drive.clone()).collect();
    let n = rails.len();
    if n != 8 {
        return Err(format!("{n} rails, not 8"));
    }
    let mut ctl = ParityCtl::new(Law::new(steps.0, &steps.1)?);
    let mut sched: Vec<Stepper> = (0..n).map(|_| Stepper::new(guarded_for(d))).collect();
    let mut acc = vec![Acc::default(); n];
    let held = bal.map_or(Vec::new(), |fb| bbd::ballast_states(&rails, fb));
    let bank = seg::bank_states(d, &rails);
    let model = crate::bank_card_key::model_text(p.cx.bench.tools())?;
    let mut r = Looped {
        cycles: vec![Vec::new(); n],
        drives: start.iter().map(|x| vec![x.clone()]).collect(),
        held: vec![None; n],
        segments: Vec::new(),
        ballast: vec![Vec::<BalCycle>::new(); if bal.is_some() { n } else { 0 }],
    };
    let mut log = Vec::new();
    let mut state: Option<seg::State> = None;
    for (first, len) in segs {
        let cx = if len == SEGMENT { p.cx } else { cx8 };
        let guard = (first < refuse_below).then(crate::ngspice::refuse_runs);
        let at = (p.pattern, first, total);
        let (got, bals, cached, logic) =
            seg::segment(cx, &rails, at, state.as_ref(), (&model, dir), bal)?;
        drop(guard);
        if first < refuse_below && !cached {
            return Err(format!("segment {first} was not a store hit"));
        }
        let jump = state
            .as_ref()
            .map(|e| restart_jump(e, &got.start, &bank, &held));
        for c in first..first + len {
            for (k, rl) in rails.iter().enumerate() {
                let sd = phase_seed(seed, rl.ph);
                for (j, v) in got.cycles[k][c - first].strobed.iter().enumerate() {
                    let dec = s.decide(d, sd, c, j, *v);
                    s.count(d, &mut acc[k], c, j, dec);
                }
            }
            let window = (c + 1).is_multiple_of(M);
            if !(window || sub_step(c)) {
                continue;
            }
            let dc: [f64; 8] = std::array::from_fn(|k| acc[k].dc as f64);
            let sums = [0, 1].map(|q| (0..4).map(|j| dc[q + 2 * j]).sum::<f64>());
            if window {
                let scale: [[f64; 5]; 8] =
                    std::array::from_fn(|k| hold_scale(&mut sched[k], c, &acc[k]));
                let rows: [Row; 8] = std::array::from_fn(|k| row(&acc[k]));
                ctl.window(&rows, c / M, Some(&scale));
                acc.iter_mut().for_each(|a| *a = Acc::default());
            } else {
                ctl.sub_window(&dc);
            }
            let a = ctl.drive();
            for (k, rl) in rails.iter_mut().enumerate() {
                rl.drive = apply(&start[k], &a[k], (steps.0, &steps.1));
                r.drives[k].push(rl.drive.clone());
            }
            let ctl = ctl.clone();
            log.push(Update {
                cycle: c,
                window,
                sums,
                ctl,
                a,
            });
        }
        r.cycles
            .iter_mut()
            .zip(got.cycles)
            .for_each(|(a, c)| a.extend(c));
        r.ballast
            .iter_mut()
            .zip(bals)
            .for_each(|(a, c)| a.extend(c));
        let meta = got.meta;
        r.segments.push(SegRun {
            first,
            meta,
            cached,
            jump,
            logic,
        });
        on_seg(r.segments.last().expect("pushed"), &r.cycles);
        state = Some(got.end);
    }
    r.held = sched.iter().map(|x| x.held).collect();
    let holds = sched.iter().map(|x| x.counts).collect();
    Ok(ParityRun {
        looped: r,
        log,
        holds,
    })
}

/// [`crate::bank_slow_block::seam`] with flanks of `flank` cycles: the
/// worst per-(phase, harmonic) step across `at − 1 → at` against the
/// largest interior step over cycles `at − flank .. at + flank` (none
/// unless both flanks are whole).
pub fn seam_flank(d: &Design, cycles: &[Vec<PhaseCycle>], at: usize, flank: usize) -> Option<Seam> {
    if at < flank || flank < 2 || cycles.is_empty() || cycles.iter().any(|c| at + flank > c.len()) {
        return None;
    }
    Some(seam_span(d, cycles, at, at - flank, at + flank))
}

/// The per-cycle TSV of a run's cycles (the columns of Gate 3c's
/// unperturbed control, then `v_h = dV0 − H_odd`), V.
pub fn cycles_tsv(d: &Design, cycles: &[Vec<PhaseCycle>]) -> String {
    let mut t = String::from("ph\tc\tdv0\th_odd\tv_l\tband");
    for k in ODD {
        let _ = write!(t, "\tre{k}\tim{k}");
    }
    t.push_str("\tv_h\n");
    let none = vec![Cx::default(); 10];
    for (ph, cs) in cycles.iter().enumerate() {
        for (c, y) in cs.iter().enumerate() {
            let x = pb::reading(d, &y.co.v, &none);
            let _ = write!(
                t,
                "{ph}\t{c}\t{:e}\t{:e}\t{:e}\t{:e}",
                x.dv0,
                x.h_odd,
                x.v_l(),
                y.co.band
            );
            for k in ODD {
                let v = pb::delta(d, &y.co.v, k);
                let _ = write!(t, "\t{:e}\t{:e}", v.re, v.im);
            }
            let _ = writeln!(t, "\t{:e}", x.v_h());
        }
    }
    t
}

/// The drive log's TSV: per update and rail the controller's terms and
/// the drive (`a`: `d0` and steps; `dc_na`: the DC change, nA, at `d0`).
pub fn drives_tsv(log: &[Update], d0: f64) -> String {
    let mut t = String::from("cycle\tkind\tph\tsum\tuc\tic\tid0\tid1\tid2\tdc_na\ta0");
    for k in ODD {
        let _ = write!(t, "\tre{k}\tim{k}");
    }
    t.push('\n');
    for u in log {
        for (ph, a) in u.a.iter().enumerate() {
            let (q, x) = (ph % 2, &u.ctl);
            let kind = if u.window { "window" } else { "common" };
            let _ = write!(
                t,
                "{}\t{kind}\t{ph}\t{}\t{:.9e}\t{:.9e}",
                u.cycle, u.sums[q], x.uc[q], x.ic[q]
            );
            for v in x.id[q] {
                let _ = write!(t, "\t{v:.9e}");
            }
            let _ = write!(t, "\t{:.9e}", a[0] * d0 * 1e9);
            for v in a {
                let _ = write!(t, "\t{v:.9e}");
            }
            t.push('\n');
        }
    }
    t
}
