//! Issue #754 Gate 2: the pre-registered decision rule (`verdict`), its
//! Tier 1 cases and the run's integrity checks (`integrity`, shared with
//! #774's Gate 3). `bank_slow_block_symtree_g2::gate2_run` feeds it.
use crate::bank_slow_block::{LOOP, MISSING_UPDATE, segments_with, whole};
use crate::bank_slow_block_ballast::harmonics;
use crate::bank_slow_block_ballast_cal::ballast_checks;
use recant_spice::bank::Design;
use recant_spice::bank_ballast::FinBallast;
use recant_spice::bank_slow_block::{self as sb, Looped};
use recant_spice::bank_slow_block_seg::SEGMENT;
use recant_spice::bank_slow_parity::{M, MC};
use recant_spice::bank_slow_parity_run::{ParityRun, seam_flank};
use recant_spice::ngspice_budget::{Ledger, check};

/// A run's integrity checks (issue #754, Gate 2's; #774's Gate 3 and
/// parity-mode runs read them through [`Integrity::term_fails`]).
pub(crate) struct Integrity {
    /// The worst `|Σres/Σdel|` of the energy account.
    pub(crate) res: f64,
    /// The worst `.ic` jump at a restart (bank, block, ballast), V.
    pub(crate) jump: f64,
    /// The worst judged passive seam ratio.
    pub(crate) seams: f64,
    /// Every segment's logic functional with `used <= 1`.
    pub(crate) logic: bool,
    /// The failures of the segments', ballast, whole-run, ledger
    /// (`Budget::check`) and ngspice audit checks.
    pub(crate) fails: Vec<String>,
}

impl Integrity {
    /// Energy residual bar: `|Σres/Σdel| <= 1e-4`.
    pub(crate) const MAX_RES: f64 = 1e-4;
    /// Restart `.ic` continuity bar: `<= 1 µV`.
    pub(crate) const MAX_JUMP: f64 = 1e-6;
    /// Passive seam ratio bar: `<= 3×` flanking interior steps.
    pub(crate) const MAX_SEAM: f64 = 3.0;

    /// Failures of the numeric integrity terms and `logic_ok` (not
    /// `self.fails`). Owns every threshold and its formatted message.
    pub(crate) fn term_fails(&self, logic_ok: bool) -> Vec<String> {
        let mut out = Vec::new();
        if !(self.res.is_finite() && self.res <= Self::MAX_RES) {
            out.push(format!("res {:e} > {:e}", self.res, Self::MAX_RES));
        }
        if !(self.jump.is_finite() && self.jump <= Self::MAX_JUMP) {
            out.push(format!(".ic jump {:e} V > {:e}", self.jump, Self::MAX_JUMP));
        }
        if !(self.seams.is_finite() && self.seams <= Self::MAX_SEAM) {
            out.push(format!(
                "passive seam {:.2}x > {}",
                self.seams,
                Self::MAX_SEAM
            ));
        }
        if !logic_ok {
            out.push("a segment's logic failed".into());
        }
        out
    }

    /// Gate 2's integrity: no failure in `self.fails` and every numeric
    /// term within its bar (the logic is Gate 2's rule's own term).
    pub(crate) fn ok(&self) -> bool {
        self.fails.is_empty() && self.term_fails(true).is_empty()
    }

    /// All integrity failures: `self.fails` plus [`Self::term_fails`].
    pub(crate) fn all_fails(&self, logic_ok: bool) -> Vec<String> {
        let mut out = self.fails.clone();
        out.extend(self.term_fails(logic_ok));
        out
    }

    /// Parity-mode integrity failures: replaces [`whole`]'s 1-update-per-32
    /// term with parity mode's own update count (window + common steps from
    /// `c = M`) and appends [`Self::term_fails`]. Returns `(fails, dropped)`.
    pub(crate) fn parity_fails(
        &self,
        r: &ParityRun,
        total: usize,
        logic_ok: bool,
    ) -> (Vec<String>, usize) {
        let want = 1 + 1 + (total / M - 1) * (M / MC);
        let mut fails: Vec<String> = self
            .fails
            .iter()
            .filter(|x| x.as_str() != MISSING_UPDATE)
            .cloned()
            .collect();
        let dropped = self.fails.len() - fails.len();
        if r.looped.drives.iter().any(|x| x.len() != want) || r.log.len() + 1 != want {
            fails.push(format!(
                "an update is missing (parity mode: {want} drives per rail, log {})",
                r.log.len()
            ));
        }
        fails.extend(self.term_fails(logic_ok));
        (fails, dropped)
    }
}

/// Length (cycles) of segment `i` in `r`.
pub(crate) fn seg_len(r: &Looped, i: usize) -> usize {
    let total = r.cycles.first().map_or(0, Vec::len);
    let end = r.segments.get(i + 1).map_or(total, |s| s.first);
    end.saturating_sub(r.segments[i].first)
}

/// Symmetric flank width (cycles) at segment `i`'s restart boundary (`None`
/// for segment 0): the shorter of the two flanking segments, so no neighbor
/// restart sits inside the flank (`SEGMENT` = 16 for 16-cycle runs and Law
/// (b)'s `c16`; `LEG_8.cycles` = 8 from `c32` onward).
pub(crate) fn seg_flank(r: &Looped, i: usize) -> Option<usize> {
    (i > 0).then(|| seg_len(r, i - 1).min(seg_len(r, i)))
}

/// `(flank, Seam)` at segment `i`'s restart boundary (`None` for segment 0
/// or incomplete flanks).
pub(crate) fn seg_seam(d: &Design, r: &Looped, i: usize) -> Option<(usize, sb::Seam)> {
    let flank = seg_flank(r, i)?;
    let sm = seam_flank(d, &r.cycles, r.segments[i].first, flank)?;
    Some((flank, sm))
}

/// Whether an 8-cycle restart (`flank < SEGMENT`) at cycle `at` coincides
/// with a scheduled `FinBallast` code transition (`fb.toggles(at) > 0`),
/// excluded cleanly by name/cycle from passive-seam gating.
pub(crate) fn ballast_onset_excluded(fb: Option<&FinBallast>, flank: usize, at: usize) -> bool {
    flank < SEGMENT && fb.is_some_and(|b| b.toggles(at as i64) > 0)
}

/// Whether segment `i`'s restart boundary is judged as a passive seam.
pub(crate) fn is_judged_passive_seam(r: &Looped, i: usize, fb: Option<&FinBallast>) -> bool {
    let Some(flank) = seg_flank(r, i) else {
        return false;
    };
    let at = r.segments[i].first;
    at > 0 && !at.is_multiple_of(LOOP.m) && !ballast_onset_excluded(fb, flank, at)
}

/// Worst passive seam ratio across all judged passive restarts of `r`,
/// using each restart's own flanking segment width ([`seg_seam`]).
pub(crate) fn passive_seams(d: &Design, r: &Looped, fb: Option<&FinBallast>) -> f64 {
    (0..r.segments.len())
        .filter(|&i| is_judged_passive_seam(r, i, fb))
        .filter_map(|i| seg_seam(d, r, i))
        .map(|(_, x)| x.amp_ratio.max(x.deg_ratio))
        .fold(0.0, f64::max)
}

/// The integrity checks of run `r` of `cycles` cycles with the ballast
/// `fb`, its runs on `ledger`.
pub(crate) fn integrity(
    d: &Design,
    r: &Looped,
    (fb, cycles): (&FinBallast, usize),
    ledger: &Ledger,
) -> Integrity {
    let mut fails = segments_with(d, r, Some(fb));
    let h = harmonics(d, r);
    let res = h.iter().map(|x| x.2.abs()).fold(0.0, f64::max);
    let jump = r
        .segments
        .iter()
        .filter_map(|s| s.jump)
        .map(|j| j.bank.max(j.block).max(j.ballast))
        .fold(0.0, f64::max);
    let seams = passive_seams(d, r, Some(fb));
    fails.extend(ballast_checks(r, fb, cycles));
    fails.extend(whole(r, cycles));
    fails.extend(check(ledger).1);
    fails.extend(recant_spice::ngspice::audit().1);
    Integrity {
        res,
        jump,
        seams,
        logic: logic_table(r),
        fails,
    }
}

/// Print the per-segment logic summary; whether every segment is
/// functional within its tolerances.
pub(crate) fn logic_table(r: &Looped) -> bool {
    let mut ok = 0;
    let mut w: [(f64, usize, String); 5] = std::array::from_fn(|_| (0.0, 0, String::new()));
    for (i, s) in r.segments.iter().enumerate() {
        let Some(g) = &s.logic else { continue };
        ok += usize::from(g.functional() && g.used() <= 1.0);
        for u in &g.units {
            for (k, x) in [u.start, u.swing, u.track, u.rule, u.used()]
                .into_iter()
                .enumerate()
            {
                if x > w[k].0 {
                    w[k] = (x, i, u.name.clone());
                }
            }
        }
    }
    let n = r.segments.len();
    eprintln!("### logic: {ok}/{n} segments functional with used <= 1");
    eprintln!("| check | worst | segment | unit |");
    eprintln!("|---|---|---|---|");
    for (k, name) in ["start", "swing", "track", "rule", "used"]
        .iter()
        .enumerate()
    {
        eprintln!("| {name} | {:.4e} | {} | {} |", w[k].0, w[k].1, w[k].2);
    }
    ok == n && r.segments.iter().all(|s| s.logic.is_some())
}

/// The rails held by the end of `by` (the end cycle of each first hold).
pub(crate) fn held_by(held: &[Option<usize>], by: usize) -> usize {
    held.iter().filter(|h| h.is_some_and(|c| c <= by)).count()
}

/// What the pre-registered Gate 2 rule reads from a run.
#[derive(Clone)]
pub(crate) struct Outcome {
    /// The run's cycles.
    pub(crate) cycles: usize,
    /// Per rail, the end cycle of its first hold.
    pub(crate) held: Vec<Option<usize>>,
    /// Derived-margin departures ([`bad`]) over cycles 1024–1535,
    /// 1280–1535 and the extension 1536–(`cycles` - 1) (`0` at 1,536).
    pub(crate) exits: (usize, usize, usize),
    /// Every segment's logic functional with `used <= 1`.
    pub(crate) logic: bool,
    /// Net η of the high loop, `(slice, bank)`.
    pub(crate) eta: (f64, f64),
    /// The integrity checks all pass.
    pub(crate) integrity: bool,
}

/// A window's departures: its exits plus its cycles out of the margins,
/// so a rail that starts and stays out of the margins is not clean.
pub(crate) fn bad(x: &sb::Exits) -> usize {
    x.total() + x.total_out()
}

/// The pre-registered Gate 2 decision rule (issue #754).
///
/// - Every outcome other than STAGE CHECK needs logic, η and integrity
///   (`ok`). Contingency A needs them too, which is stricter than the
///   issue's short form ("8/8 held, 0 exits in 1,280–1,535").
/// - At 1,536 cycles: PASS, else Contingency A (extend to 2,048).
/// - After the extension (`cycles > 1536`): Contingency A also needs
///   0 departures over 1,536–(`cycles` - 1). It passes or it halts.
/// - Contingency B HALT is the fall-through: neither PASS nor
///   Contingency A holds.
pub(crate) fn verdict(o: &Outcome) -> &'static str {
    let eta = o.eta.0 >= 0.975 && o.eta.1 >= 0.986;
    let ok = o.logic && eta && o.integrity;
    let all = held_by(&o.held, o.cycles.saturating_sub(1)) == 8;
    let a = all && o.exits.1 == 0 && ok;
    if o.cycles < 1536 {
        "STAGE CHECK (no verdict before 1,536 cycles)"
    } else if o.cycles > 1536 && a && o.exits.2 == 0 {
        "CONTINGENCY A PASS (post-extension)"
    } else if o.cycles > 1536 {
        "CONTINGENCY B HALT"
    } else if held_by(&o.held, 1023) == 8 && o.exits.0 == 0 && ok {
        "CRITERION 3 PRIMARY PASS"
    } else if a {
        "CONTINGENCY A (extend to 2,048)"
    } else {
        "CONTINGENCY B HALT"
    }
}

/// The recorded Gate 2 run (README, issue #754): 4/8 rails held by
/// cycle 1,023 and the high-loop η under the bar give CONTINGENCY B HALT.
#[test]
fn gate2_recorded_outcome_is_contingency_b_halt() {
    let rec = Outcome {
        cycles: 1536,
        held: vec![
            Some(511),
            Some(1535),
            None,
            Some(735),
            None,
            None,
            Some(927),
            Some(511),
        ],
        exits: (0, 0, 0),
        logic: true,
        eta: (0.97150, 0.98504),
        integrity: true,
    };
    assert_eq!(held_by(&rec.held, 1023), 4);
    assert_eq!(held_by(&rec.held, 1535), 5);
    assert_eq!(verdict(&rec), "CONTINGENCY B HALT");
    // all held by 1,023 still halts on η alone
    let held = vec![Some(511); 8];
    let all = Outcome { held, ..rec };
    assert_eq!(verdict(&all), "CONTINGENCY B HALT");
    let pass = Outcome {
        eta: (0.975, 0.986),
        ..all
    };
    assert_eq!(verdict(&pass), "CRITERION 3 PRIMARY PASS");
    let mut h1055 = pass.held.clone();
    h1055[2] = Some(1055);
    let one = Outcome {
        held: h1055,
        ..pass.clone()
    };
    assert_ne!(verdict(&one), "CRITERION 3 PRIMARY PASS");
    let broken = Outcome {
        integrity: false,
        ..pass.clone()
    };
    assert_eq!(verdict(&broken), "CONTINGENCY B HALT");
    let spill = Outcome {
        exits: (2, 0, 0),
        ..pass.clone()
    };
    assert_eq!(verdict(&spill), "CONTINGENCY A (extend to 2,048)");
    let ext = Outcome {
        cycles: 2048,
        ..spill.clone()
    };
    assert_eq!(verdict(&ext), "CONTINGENCY A PASS (post-extension)");
    let again = Outcome {
        exits: (2, 0, 1),
        ..ext
    };
    assert_eq!(verdict(&again), "CONTINGENCY B HALT");
    let late = Outcome {
        held: vec![Some(1535); 8],
        exits: (3, 0, 0),
        ..pass
    };
    assert_eq!(verdict(&late), "CONTINGENCY A (extend to 2,048)");
    let short = Outcome {
        cycles: 1024,
        ..late
    };
    assert!(verdict(&short).starts_with("STAGE CHECK"));
    let bad = Outcome {
        cycles: 1536,
        logic: false,
        ..short
    };
    assert_eq!(verdict(&bad), "CONTINGENCY B HALT");
}

#[test]
fn integrity_term_fails_and_ok_single_source() {
    let base = Integrity {
        res: Integrity::MAX_RES,
        jump: Integrity::MAX_JUMP,
        seams: Integrity::MAX_SEAM,
        logic: true,
        fails: Vec::new(),
    };
    assert!(base.ok() && base.term_fails(true).is_empty());
    assert_eq!(base.term_fails(false).len(), 1);
    assert!(
        !Integrity {
            res: 1.1e-4,
            ..base
        }
        .ok()
    );
    assert_eq!(
        Integrity {
            res: f64::NAN,
            jump: 2e-6,
            seams: 3.1,
            logic: false,
            fails: vec!["audit".into()],
        }
        .all_fails(false)
        .len(),
        5
    );
}

#[test]
fn lawb_eight_cycle_flank_catches_single_restart_spike_with_neighbors() {
    use crate::bank_slow_block_symtree_g3_go::{design, pair};
    use recant_spice::bank::{Cx, ORDER};
    use recant_spice::bank_ballast as bb;
    use recant_spice::bank_cosim::CoCycle;
    use recant_spice::bank_cosim_rot::LEG_8;
    use recant_spice::bank_slow::STROBES;
    use recant_spice::bank_slow_block::{SegRun, seam};
    use recant_spice::bank_slow_block_seg::{Meta, PhaseCycle};
    use recant_spice::bank_trace::Stage;

    let (d, _) = design();
    let mut base_v = vec![Cx::default(); ORDER + 1];
    base_v[0] = Cx::new(0.5 * d.pick.vdd, 0.0);
    for k in d.bank.harmonics() {
        base_v[k] = d.target(k);
    }
    let mk_cycle = |c: usize, bump: f64| {
        let mut v = base_v.clone();
        // Smooth 0.05 %/cycle drift plus any injected restart spike on k = 3.
        let scale = 1.0 + 5e-4 * c as f64 + bump;
        v[3] = v[3].scale(scale);
        PhaseCycle {
            co: CoCycle {
                v,
                wave: 0.0,
                band: 0.0,
                res: 0.0,
                delivered: 1.0,
                recovered: 1.0,
                block: (0.0, 0.0),
                sustained: 0.0,
                stored: (0.0, 0.0),
            },
            strobed: vec![0.0; STROBES],
        }
    };
    // 64 cycles with Law (b)'s segment layout [0, 16, 32, 40, 48, 56].
    // Inject a +0.5 % step at c40 AND neighboring 8-cycle restarts c32, c48:
    // under a 16-cycle flank, c32/c48 lie inside c40's flank and hide c40
    // (~1x); under an 8-cycle flank, c40 stands out at ~10x (> 3x).
    let spike = |c: usize| {
        let mut s = 0.0;
        for at in [32, 40, 48] {
            if c >= at {
                s += 5e-3;
            }
        }
        s
    };
    let cycles: Vec<Vec<PhaseCycle>> = (0..2)
        .map(|ph| {
            (0..64)
                .map(|c| mk_cycle(c, if ph == 0 { spike(c) } else { 0.0 }))
                .collect()
        })
        .collect();
    let segs: Vec<SegRun> = [0, 16, 32, 40, 48, 56]
        .into_iter()
        .map(|first| SegRun {
            first,
            meta: Meta {
                wall: 1.0,
                peak: 0,
                points: 0,
            },
            cached: true,
            jump: None,
            logic: None,
        })
        .collect();
    let looped = Looped {
        cycles,
        drives: Vec::new(),
        held: Vec::new(),
        segments: segs,
        ballast: Vec::new(),
    };
    // Old 16-cycle flank is weakened to ~1x by the neighboring 8-cycle restarts:
    let s16 = seam(&d, &looped.cycles, 40).unwrap();
    assert!(s16.amp_ratio < 1.5, "16-cycle flank weakened: {s16:?}");
    // Fixed 8-cycle flank catches c40 cleanly (> 3x):
    let (flank40, s8) = seg_seam(&d, &looped, 3).unwrap();
    assert_eq!(flank40, LEG_8.cycles);
    assert!(s8.amp_ratio > Integrity::MAX_SEAM, "8-cycle flank: {s8:?}");
    assert_eq!(
        seg_flank(&looped, 1),
        Some(SEGMENT),
        "c16 keeps 16-cycle flank"
    );

    // With the FinBallast plan, c48 (toggles > 0) is cleanly excluded while
    // c40 (toggles == 0) is still judged and fails Integrity::term_fails:
    let st = Stage::of_data().unwrap();
    let fb = FinBallast::new(&bb::trace(), 64, &st, (&pair().nmos, d.pick.vdd)).unwrap();
    assert!(fb.toggles(48) > 0 && fb.toggles(40) == 0);
    assert!(
        !is_judged_passive_seam(&looped, 4, Some(&fb)),
        "c48 excluded"
    );
    assert!(is_judged_passive_seam(&looped, 3, Some(&fb)), "c40 judged");
    assert!(is_judged_passive_seam(&looped, 1, Some(&fb)), "c16 judged");
    let worst = passive_seams(&d, &looped, Some(&fb));
    assert!(worst > Integrity::MAX_SEAM, "worst {worst}");
    let ig = Integrity {
        res: 0.0,
        jump: 0.0,
        seams: worst,
        logic: true,
        fails: Vec::new(),
    };
    assert!(!ig.ok());
    assert!(
        ig.term_fails(true)
            .iter()
            .any(|m| m.starts_with("passive seam"))
    );
}
