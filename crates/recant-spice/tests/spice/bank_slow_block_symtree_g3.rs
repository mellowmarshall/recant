//! Issue #774 Gate 3: Gate 2's coupled run (10 MHz SRAM 0.70 V, #383's
//! traps, #729's calibrated ballast, `LOOP`, `LAW`, the pick's guarded
//! hold, seed `0`, logic per segment) on the 4-way rotated SymTree block
//! (`Ctx::rot4`), its plant from the two-pass `T/8192` block-cal
//! (`bank_block_cal_run`). The store: `RECANT_G3_STORE` (default
//! `/data/Dev/recant/bank-store-symtree-g3`).
//!
//! - `gate3_precheck`: no ngspice (every run refused). The cached ballast
//!   calibration, the composite deck (2,352 FETs) and its estimate, the
//!   2,048-cycle plan's prefix (and the 256-cycle run's, so Step 3 reads
//!   Step 2's segments), the block-cal estimate.
//! - `gate3_step1`: block-cal Pass 1 and Pass 2, then segment 0; the
//!   controller's open-loop parity on Gate 2's counters and the closed
//!   loop's 200-seed Gate 2 back-test, then Step 1's GO rule on seg0's
//!   `dV0(0)` with Gate 3's `G_dc` and the logic of Pass 1, Pass 2 and
//!   seg0 on all four slices, and Step 1.5's forecast at 1.5× `G_dc`
//!   (`rp::G_DC_G3_HIGH`, at least 95 % of 200 seeds). Panics on NO-GO.
//! - `gate3_run`: `RECANT_G3_CYCLES` (default 1536; 256 for Step 2) on the
//!   same store from Gate 3b's Pass 2b drives
//!   (`bank_slow_block_symtree_g3b::exact_plant`); Gate 2's integrity
//!   checks, Step 2's GO rule from 256 cycles (and each rail's `H_odd`
//!   peak to peak over `16 .. 256`, logged), the Gate 2 rule from 1,536.
//!   Its restart segments run #803's complete-OP `uic` ([`coupled_ctx`];
//!   parity: `bank_slow_block_symtree_g3c_uic`).
use crate::bank_slow_block::{LAW, LOOP};
use crate::bank_slow_block_ballast_cal::status;
pub(crate) use crate::bank_slow_block_symtree_g2::{
    GATE2_STORE, PLAN, SEED, coupled_ctx_in, fets, seg_deck,
};
use crate::bank_slow_block_symtree_g2_rule::{Outcome, bad, held_by, integrity, verdict};
use crate::bank_slow_block_symtree_g3_go::{
    BY, G2_ACCS, G2_HELD, PASS1_BYTES, Step1, Step2, parse_accs, step1_go, step2_go,
};
use crate::bank_slow_block_symtree_g3_loop as lp;
use recant_spice::bank_ballast::{self as bb, FinBallast};
use recant_spice::bank_ballast_cal as cal;
use recant_spice::bank_block_cal_run::{self as bcr, Frozen, NO_EVENS, Pass};
use recant_spice::bank_cosim::{self as bc};
use recant_spice::bank_cosim_coupled::Banked;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_cosim_rot::{LABEL, covers_slices, first_segment, segment_chain};
use recant_spice::bank_g3_replay as rp;
use recant_spice::bank_slow_block::{self as sb, Looped, Plant, exits};
use recant_spice::bank_slow_block_seg::{self as seg, SEGMENT};
use recant_spice::bank_slow_cost::COST;
use recant_spice::ngspice_budget::{Ledger, check, recording};
use std::path::{Path, PathBuf};

const C3_CAL: &str = "/data/Dev/recant/bank-store-c3/bank-ballast-cal";
pub(crate) const DEFAULT_STORE: &str = "/data/Dev/recant/bank-store-symtree-g3";
pub(crate) const GIB: f64 = (1u64 << 30) as f64;

pub(crate) fn store() -> PathBuf {
    recant_spice::harness_env::g3_store(DEFAULT_STORE)
}

/// Resolve `p` to an absolute canonical path even when its leaf directories do
/// not exist yet, normalizing `.` and `..` in the non-existent tail.
fn canonical_or_ancestor(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap().join(p)
    };
    let mut norm = PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                norm.pop();
            }
            other => norm.push(other.as_os_str()),
        }
    }
    let mut cur = norm.as_path();
    let mut tail = Vec::new();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
    }
    let mut base = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    base
}

/// Copy `from` to `to` (recursively when `from` is a directory), skipping
/// files that already exist at `to`. Rejects destinations equal to or nested
/// inside `from` before creating any directory so recursive copies cannot loop.
pub(crate) fn copy_missing(from: &Path, to: &Path) {
    if from.is_dir() {
        let src = std::fs::canonicalize(from).unwrap();
        let dst = canonical_or_ancestor(to);
        assert!(
            !dst.starts_with(&src),
            "copy_missing destination `{}` is inside source `{}`",
            to.display(),
            from.display()
        );
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let p = e.unwrap().path();
            copy_missing(&p, &to.join(p.file_name().unwrap()));
        }
    } else if !to.exists() {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::copy(from, to).unwrap();
    }
}

/// The coupled context on the rotated block; Gate 2's bench copied in.
/// Restart segments use #803's complete-OP `uic` (`Ctx::uic_restart`):
/// segment 0, the block-cal passes and Pass 2b's legs have no restart
/// state, so their store keys do not change.
pub(crate) fn coupled_ctx() -> Ctx {
    let bench = store().join("bank-cosim");
    copy_missing(
        &Path::new(GATE2_STORE).join("bank-cosim/bench.tsv"),
        &bench.join("bench.tsv"),
    );
    let mut cx = coupled_ctx_in(&bench);
    (cx.rot4, cx.uic_restart) = (true, true);
    cx
}

/// The plan, calibrated from the cached run (copied from `bank-store-c3`).
pub(crate) fn ballast(cx: &Ctx) -> FinBallast {
    let nmos = cx.bench.setup.pair.nmos.clone();
    let fb = FinBallast::new(&bb::trace(), PLAN, &cx.stage, (&nmos, cx.timing.vdd)).unwrap();
    let dir = store().join("bank-ballast-cal");
    copy_missing(Path::new(C3_CAL), &dir);
    let (c, cached) = cal::measure(cx, &fb, &dir).unwrap();
    assert!(cached, "the ballast calibration was not cached");
    fb.with_cal(c)
}

/// Block-cal Pass 1, the frozen plant terms, Pass 2.
pub(crate) fn block_cal(cx: &Ctx, fb: &FinBallast, ledger: &Ledger) -> (Pass, Frozen, Pass) {
    let dir = store().join("rot4-block-cal");
    let p1 = recording(ledger, || bcr::run_pass(cx, &dir, &NO_EVENS, 1)).unwrap();
    let f = bcr::freeze(cx, &p1, fb).unwrap();
    let ev = bcr::coupled_evens(&cx.design, &f, fb).unwrap();
    let p2 = recording(ledger, || bcr::run_pass(cx, &dir, &ev, 2)).unwrap();
    let fj = |x: [f64; 8]| x.map(|v| (v * 1e18).round() / 1e3);
    eprintln!(
        "### Pass 1 c_block fF {:?}, blk_net fJ {:?}",
        fj(p1.c_block),
        fj(p1.blk_net)
    );
    eprintln!(
        "### frozen: R_quads {}, odd spread {:.4} %, max odd/even {:.4}/{:.4} fF",
        f.r_quads,
        100.0 * f.odd_spread,
        f.max_odd_even.0 * 1e15,
        f.max_odd_even.1 * 1e15
    );
    eprintln!(
        "### Pass 2 c_block fF {:?}, blk_net fJ {:?}; estimates {:.3}/{:.3} GiB",
        fj(p2.c_block),
        fj(p2.blk_net),
        p1.bytes as f64 / GIB,
        p2.bytes as f64 / GIB
    );
    (p1, f, p2)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads stores; no ngspice)"]
fn gate3_precheck() {
    let _refuse = recant_spice::ngspice::refuse_runs();
    let cx = coupled_ctx();
    let (d, t) = (&cx.design, &cx.timing);
    let fb = ballast(&cx);
    // the plan's start rails on an R-C stand-in block (no store read)
    let b = recant_spice::bank_cosim_jobs::block_bytes(18, &t.shape, Some(819.2));
    eprintln!(
        "### plain one-slice block_bytes at T/8192: {:.3} GiB; rot4 Pass 1 pin {:.3} GiB",
        b as f64 / GIB,
        PASS1_BYTES as f64 / GIB
    );
    let rails = stand_in_rails(&cx, &fb);
    let (own, names) = seg_deck(&cx, &rails, &fb, (0, 1536));
    let traps = d.res.len() - d.bank.harmonics().count();
    let est = seg::bytes((8, SEGMENT, traps), (names + 3 * 8, bc::STEPS));
    eprintln!(
        "### rot4 coupled deck: {} FETs, {names} kept nodes, segment estimate {:.3} GiB",
        fets(&own),
        est as f64 / GIB
    );
    assert_eq!(fets(&own), 2352, "4 × 556 block + 128 ballast FETs");
    for first in (0..1536).step_by(SEGMENT) {
        let at = |total| seg_deck(&cx, &rails, &fb, (first, total)).0;
        let long = at(1536);
        assert_eq!(long, at(PLAN), "segment {first}");
        if first < 256 {
            assert_eq!(at(256), long, "Step 2's segment {first}");
        }
    }
    let pass = bcr::pass_bytes(&cx).unwrap();
    let p1 = bcr::deck(&cx, &NO_EVENS, 1).unwrap();
    let sin = p1.lines().filter(|l| l.contains(" SIN(")).count();
    eprintln!(
        "### block-cal: Pass 1 deck {} FETs, {sin} SIN sources, estimate {:.3} GiB",
        fets(&p1),
        pass as f64 / GIB
    );
    assert_eq!((pass, fets(&p1), sin), (PASS1_BYTES, 2224, 40));
    assert!(pass <= recant_spice::ngspice_budget::MEMORY);
    assert_eq!(
        recant_spice::ngspice::audit().0,
        0,
        "an ngspice run was made"
    );
    assert!(
        est <= recant_spice::ngspice_budget::MEMORY,
        "segment estimate {:.3} GiB",
        est as f64 / GIB
    );
}

/// The plant's rails from an R-C block of the slice's mean load (the
/// precheck's deck shape only; the run's come from the block-cal).
fn stand_in_rails(cx: &Ctx, fb: &FinBallast) -> Vec<Banked> {
    let d = &cx.design;
    let blk = recant_spice::bank::Load {
        c: 4.0 * 3.0e-15,
        tau: cx.stage.tau,
    };
    let mut i = vec![recant_spice::bank::Cx::default(); recant_spice::bank::ORDER + 1];
    for k in d.bank.harmonics() {
        i[k] = blk.y(d.w(k)) * d.target(k);
    }
    let s = bc::Split::new(d, i[1], cx.stage.tau);
    let r: Vec<Banked> = (0..8)
        .map(|ph| Banked {
            ph,
            split: s,
            drive: bc::Drive::locked(d, &s, &i),
            control: None,
            even: Some(Default::default()),
        })
        .collect();
    fb.rails(d, &r).unwrap()
}

/// The plant from the block-cal (rails pre-ballast, the ballast on) and
/// its two passes.
fn plant<'a>(cx: &'a Ctx, ledger: &Ledger) -> (Plant<'a>, FinBallast, (Pass, Pass)) {
    let fb = ballast(cx);
    let (p1, f, p2) = block_cal(cx, &fb, ledger);
    let rails = bcr::plant_rails(cx, &f, &p2).unwrap();
    let p = Plant {
        cx,
        pattern: LABEL,
        rails,
        ballast: Some(fb.clone()),
    };
    (p, fb, (p1, p2))
}

pub(crate) fn dv0(d: &recant_spice::bank::Design, c: &[seg::PhaseCycle]) -> Vec<f64> {
    c.iter().map(|y| y.co.v[0].re - d.pick.vdd / 2.0).collect()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn gate3_step1() {
    let ledger = Ledger::default();
    let cx = coupled_ctx();
    let d = &cx.design;
    // first (before any run): the controller's open-loop parity on Gate 2's
    // committed counters (its holds exactly), then the closed loop's
    // statistical back-test on Gate 2's plant (both panic on a miss)
    let tau = cx.stage.tau;
    let start = rp::zero(d);
    let accs = parse_accs(G2_ACCS);
    let open: Vec<_> = accs
        .iter()
        .map(|a| rp::hold(d, (&LOOP, &LAW), tau, a, &start))
        .collect();
    assert_eq!(open, G2_HELD, "open-loop parity");
    // ... and on Gate 2's cached store (fails loudly if absent), on the
    // design its cached test reads
    let (gd, gt) = crate::bank_slow_block_symtree_g3_go::design();
    crate::bank_slow_block_symtree_g3_cached::gate2_store_parity(&gd, gt);
    let (g2_all, g2_each, g2_match) = lp::gate2_back_test(d, tau);
    eprintln!(
        "### Gate 2 open loop {open:?}; closed loop 8/8 {:.1} %, per rail {g2_each:?}, {g2_match}/8",
        100.0 * g2_all
    );
    let (p, fb, (p1, p2)) = plant(&cx, &ledger);
    let dir = store().join("bank-slow-block-symtree-g3");
    let (s0, cached, logic) =
        recording(&ledger, || first_segment(&cx, &p.rails, &fb, (PLAN, &dir))).unwrap();
    let mean_dv = |w: std::ops::Range<usize>| -> Vec<f64> {
        let n = w.len() as f64;
        s0.cycles
            .iter()
            .map(|c| dv0(d, &c[w.clone()]).iter().sum::<f64>() / n)
            .collect()
    };
    // dV0(0) on the steady cycles 8 .. 16 (1 .. 16 logged)
    let (dv, dv_1) = (mean_dv(8..16), mean_dv(1..16));
    let steady: Vec<Vec<seg::PhaseCycle>> = s0.cycles.iter().map(|c| c[1..16].to_vec()).collect();
    let e = sb::energy(d, (&LOOP, &COST), &steady, 0);
    // the forecast: seg0's dV0(0) under Gate 3's G_dc
    let held = lp::gate3_holds(d, tau, &dv, SEED);
    let (mc, each) = lp::gate3_share(d, tau, &dv);
    // Step 1.5: the same forecast at the pessimistic 1.5× G_dc
    let (mc_high, each_high) = lp::gate3_share_at(d, tau, &dv, &rp::G_DC_G3_HIGH);
    let seg0_units = |g: &recant_spice::lal2_chain_logic::Logic| {
        let n: Vec<String> = g.units.iter().map(|u| u.name.clone()).collect();
        covers_slices(&segment_chain(0, PLAN).unwrap(), &n)
    };
    let lg = logic
        .as_ref()
        .is_some_and(|g| g.functional() && g.used() <= 1.0 && seg0_units(g));
    let (runs, bad_runs) = check(&ledger);
    let s = Step1 {
        dv0: dv.clone(),
        eta: (e.eta[1][0], e.eta[1][1]),
        held: held.clone(),
        mc,
        mc_high,
        budget: bad_runs.is_empty(),
        logic: [p1.logic, p2.logic, lg],
        wall: s0.meta.wall,
    };
    let mv = |v: &[f64]| {
        v.iter()
            .map(|x| (x * 1e7).round() / 1e4)
            .collect::<Vec<_>>()
    };
    eprintln!(
        "### seg0 (cached {cached}, {:.0} s): dV0(0) mV (cycles 8..16) {:?}; cycles 1..16 {:?}",
        s0.meta.wall,
        mv(&dv),
        mv(&dv_1)
    );
    eprintln!(
        "### seg0 cycles 1..16: η high loop {:.5}/{:.5}, logic Pass 1/Pass 2/seg0 {:?} (seg0 used {:?}), peak {:.3} GiB",
        s.eta.0,
        s.eta.1,
        s.logic,
        logic.map(|g| g.used()),
        s0.meta.peak as f64 / GIB
    );
    eprintln!(
        "### closed-loop replay (dV0(0), G_dc 0.880/0.953 mS): seed 0 {held:?} ({}/8 by {BY}); 200 seeds {:.1} %, per rail {each:?}",
        held_by(&held, BY),
        100.0 * mc
    );
    eprintln!(
        "### Step 1.5 closed-loop replay (dV0(0), 1.5× G_dc 1.320/1.430 mS): 200 seeds {:.1} %, per rail {each_high:?}",
        100.0 * mc_high
    );
    eprintln!("### ledger {runs:?} {bad_runs:?}");
    let f = step1_go(&s);
    eprintln!(
        "### GATE 3 STEP 1: {}",
        if f.is_empty() {
            "GO".to_string()
        } else {
            format!("NO-GO: {}", f.join("; "))
        }
    );
    assert!(f.is_empty(), "Step 1 NO-GO");
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn gate3_run() {
    let ledger = Ledger::default();
    let cycles = recant_spice::harness_env::g3_cycles(1536);
    assert!(cycles.is_multiple_of(LOOP.m) && cycles <= PLAN);
    let cx = coupled_ctx();
    let d = &cx.design;
    let (p, fb, (p1, p2)) = crate::bank_slow_block_symtree_g3b::exact_plant(&cx, &ledger);
    let dir = store().join("bank-slow-block-symtree-g3");
    let r = recording(&ledger, || {
        sb::run_progress(&p, (&LOOP, &LAW), (cycles, SEED), &dir, |x| status(d, x))
    })
    .unwrap();
    let ig = integrity(d, &r, (&fb, cycles), &ledger);
    let rot = rot_logic(&r);
    let logic = ig.logic && rot && p1.logic && p2.logic;
    let updates: usize = r.drives.iter().map(|x| x.len() - 1).sum();
    let e = sb::energy(d, (&LOOP, &COST), &r.cycles, updates);
    eprintln!(
        "### Gate 3 {cycles} cycles: held {:?}, η high loop {:.5}/{:.5}, logic {logic} (4 slices {rot}, Pass 1/2 {}/{})",
        r.held, e.eta[1][0], e.eta[1][1], p1.logic, p2.logic
    );
    eprintln!(
        "### integrity: max |Σres/Σdel| {:.2e}, worst .ic jump {:.2e} V, worst passive seam {:.2}x, {} failures",
        ig.res,
        ig.jump,
        ig.seams,
        ig.fails.len()
    );
    let mut fails = ig.all_fails(logic);
    let integrity = fails.is_empty();
    if cycles >= 256 {
        // Gate 3c's diagnostic log (non-gating), beside Gate 2's φ1..φ6
        let v: Vec<Vec<_>> = r
            .cycles
            .iter()
            .map(|c| c.iter().map(|y| y.co.v.clone()).collect())
            .collect();
        crate::bank_slow_block_symtree_g3b::step2_windows(d, "Gate 3", &v, 0..8);
        let s2 = Step2 {
            dv0: r.cycles.iter().map(|c| dv0(d, c)).collect(),
            dc: dc_signs(d, &r),
            logic,
            fails: fails.clone(),
        };
        let f = step2_go(&s2);
        eprintln!(
            "### GATE 3 STEP 2: {}",
            if f.is_empty() {
                "GO".into()
            } else {
                format!("NO-GO: {}", f.join("; "))
            }
        );
        fails = f; // criterion 3 carries every other failure
        // after the verdict: Gate 2's store can never stop it printing
        crate::bank_slow_block_symtree_g3b::gate2_windows(d);
    }
    if cycles >= 1536 {
        let late = |w: std::ops::Range<usize>| bad(&exits(d, &r.cycles, w, true));
        let o = Outcome {
            cycles,
            held: r.held.clone(),
            exits: (
                late(1024..1536),
                late(1280..1536),
                late(1536..cycles.max(1536)),
            ),
            logic,
            eta: (e.eta[1][0], e.eta[1][1]),
            integrity,
        };
        let (kept, del) = (
            p2.blk_net.iter().sum::<f64>() / 4.0,
            p2.block.cycles.iter().map(|y| y.delivered).sum::<f64>() / p2.block.cycles.len() as f64,
        );
        let loss = recant_spice::bank_slow_cost::loss_per_op(kept, del, e.eta[1]);
        eprintln!(
            "### #142: loss per slice-op {:.3}/{:.3} fJ (G = E_CMOS / loss)",
            loss[0] * 1e15,
            loss[1] * 1e15
        );
        eprintln!(
            "### GATE 3 VERDICT: {} (held by 1023: {}/8)",
            verdict(&o),
            held_by(&o.held, 1023)
        );
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Per rail, the dc counter's sign in each update window of cycles
/// `0 .. 256` at [`SEED`] (Step 2, criterion 2).
pub(crate) fn dc_signs(d: &recant_spice::bank::Design, r: &Looped) -> Vec<Vec<i64>> {
    let strobes = |c: &[seg::PhaseCycle]| -> rp::Strobes {
        c[..256]
            .iter()
            .map(|y| std::array::from_fn(|j| y.strobed[j]))
            .collect()
    };
    let rails = r.cycles.iter().enumerate();
    rails
        .map(|(p, c)| {
            let a = rp::counters(d, &LOOP, &strobes(c), (p, SEED));
            a.iter().map(|x| x.dc.signum()).collect()
        })
        .collect()
}

/// Every segment's logic covers the four rotated slices
/// ([`covers_slices`]).
pub(crate) fn rot_logic(r: &Looped) -> bool {
    let c = segment_chain(0, PLAN).unwrap();
    r.segments.iter().all(|s| {
        s.logic.as_ref().is_some_and(|g| {
            let n: Vec<String> = g.units.iter().map(|u| u.name.clone()).collect();
            covers_slices(&c, &n)
        })
    })
}
