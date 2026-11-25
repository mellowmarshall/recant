//! Issue #754 (Criterion 3) Gate 2: #752 Gate 1b's coupled run (the trapped
//! `CM = 100 fF` 8-phase bank at 10 MHz SRAM 0.70 V TT 25 °C, median wire,
//! #729's calibrated FinBallast `ballast-cal v2`, `LOOP` and `LAW`, the
//! frozen `Schedule::Guarded(GUARDED_070, WEIGHTS_070)`), the block as
//! shared trees (`K = 1` SymTree), the plant's rails from Gate 1's cached
//! 256-wave SymTree random block, the pre-registered seed `0`, and every
//! segment's block logic checked (`Ctx::check_logic`).
//!
//! - `gate2_precheck`: no ngspice. The SymTree block (a run refused), the
//!   ballast calibration (cached), the replicas (1539 on φ3), the coupled
//!   deck's FETs and estimate, and the 2,048-cycle plan's prefix: the
//!   pre-restart decks of segments 0–95 the same at 1,536 and 2,048 cycles
//!   and segment 0's store key the same.
//! - `gate2_run`: `RECANT_G2_CYCLES` (default 1536) cycles through the store
//!   `RECANT_G2_STORE` (default `/data/Dev/recant/bank-store-symtree-g2`),
//!   then the pre-registered decision rule.
use crate::bank_slow_block::{CM, LAW, LOOP, loop_energy, margin_exits, segments, whole};
use crate::bank_slow_block_ballast::{fj, harmonics};
use crate::bank_slow_block_ballast_cal::{ballast_checks, status};
use crate::bank_slow_block_symtree_g2_rule::{Outcome, bad, held_by, verdict};
use recant_spice::asap7;
use recant_spice::bank::Design;
use recant_spice::bank_ballast::{self as bb, FinBallast};
use recant_spice::bank_ballast_cal as cal;
use recant_spice::bank_ballast_deck as bbd;
use recant_spice::bank_cosim::{self as bc, Pattern};
use recant_spice::bank_cosim_coupled::{Banked, coupled_deck};
use recant_spice::bank_cosim_jobs::{Block, Ctx};
use recant_spice::bank_even as be;
use recant_spice::bank_slow_block::{self as sb, Looped, Plant, exits, seam, worst};
use recant_spice::bank_slow_block_seg::{self as seg, SEGMENT};
use recant_spice::bank_slow_cost::COST;
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_wire::Quantile;
use recant_spice::ngspice_budget::{Ledger, check, recording};
use recant_spice::vdd_flavor::Cond;
use std::io::Write;
use std::ops::Range;
use std::path::PathBuf;

const GATE1_STORE: &str = "/data/Dev/recant/symtree-store-752";
/// #752's replicas: #729's 1350 Plain copies at SymTree's φ3 load.
const REPLICAS: usize = 1539;
/// The ballast plan's cycles (issue #754 A4: a 1,536-cycle run is the
/// prefix of a 2,048-cycle one).
const PLAN: usize = 2048;
/// The pre-registered seed.
const SEED: u64 = 0;

fn store() -> PathBuf {
    std::env::var_os("RECANT_G2_STORE").map_or_else(
        || PathBuf::from("/data/Dev/recant/bank-store-symtree-g2"),
        PathBuf::from,
    )
}

fn env_usize(v: &str, d: usize) -> usize {
    std::env::var(v)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(d)
}

/// Gate 1's 256-wave SymTree random block (from Gate 1's store; a run is
/// refused).
fn symtree_block(ledger: &Ledger) -> Block {
    let dir = store().join("symtree-blocks");
    let mut c = Ctx::new_at(&asap7::tools_dir(), &dir, 0, Cond::TYPICAL).unwrap();
    c.wiring = wiring(Quantile::Median).unwrap();
    c.after_waves = 1;
    c.threads = 1;
    c.block_waves = 256;
    c.symtree = true;
    c.ro_store = Some(PathBuf::from(GATE1_STORE));
    let before = std::fs::read_dir(&dir).map(|r| r.count()).unwrap_or(0);
    let clock = std::time::Instant::now();
    let b = recording(ledger, || c.blocks_for(&dir, &[Pattern::Random]))
        .unwrap()
        .remove(0);
    let after = std::fs::read_dir(&dir).map(|r| r.count()).unwrap_or(0);
    assert_eq!(
        before, after,
        "the SymTree block was not cached: a run was made"
    );
    assert_eq!(b.rails[0].len(), 256);
    eprintln!(
        "### SymTree block read in {:.2} s: functional {}, used {:.4}",
        clock.elapsed().as_secs_f64(),
        b.outcome.functional(),
        b.outcome.used()
    );
    b
}

/// The coupled run's context: #729's bench, the block as shared trees, the
/// block's logic checked per segment.
fn coupled_ctx() -> Ctx {
    let mut cx = Ctx::new(&asap7::tools_dir(), &store().join("bank-cosim"), 0).unwrap();
    assert_eq!((cx.design.pick.f, cx.design.pick.vdd), (10e6, 0.70));
    assert_eq!(cx.cond, Cond::TYPICAL);
    cx.design = be::with_traps(&cx.design, CM);
    cx.symtree = true;
    cx.balanced = false;
    cx.check_logic = true;
    cx
}

fn plan(cx: &Ctx, cycles: usize) -> FinBallast {
    let nmos = cx.bench.setup.pair.nmos.clone();
    FinBallast::new(&bb::trace(), cycles, &cx.stage, (&nmos, cx.timing.vdd)).unwrap()
}

/// The context, the plant (its rails, start drives and even start from the
/// SymTree block, at the pre-registered [`REPLICAS`]; `Plant::new`'s own
/// split of this block gives 1542, printed) and the plan.
fn setup<'a>(cx: &'a Ctx, blocks: &[Block]) -> (Plant<'a>, FinBallast) {
    let fb = plan(cx, PLAN);
    let (c, cached) = cal::measure(cx, &fb, &store().join("bank-ballast-cal")).unwrap();
    assert!(
        cached,
        "the ballast calibration was not cached (copy of Gate 1b's)"
    );
    let fbc = fb.with_cal(c);
    let own = Plant::new(cx, blocks, Pattern::Random).unwrap();
    let own: Vec<usize> = own.rails.iter().map(|r| r.split.replicas).collect();
    eprintln!("### replicas per phase from the block's own split (Plant::new): {own:?}");
    let rails = recant_spice::bank_phases::rails_with(
        &cx.design,
        blocks,
        Pattern::Random,
        cx.stage.tau,
        Some(REPLICAS),
    )
    .unwrap();
    let mut p = Plant {
        cx,
        pattern: Pattern::Random,
        rails,
        ballast: None,
    };
    let r: Vec<usize> = p.rails.iter().map(|r| r.split.replicas).collect();
    eprintln!("### replicas per phase (run, pre-registered): {r:?}");
    assert_eq!(p.rails[3].split.replicas, REPLICAS, "φ3's replicas");
    assert!(r.iter().all(|x| *x == REPLICAS), "replicas: {r:?}");
    p.ballast = Some(fbc.clone());
    (p, fbc)
}

/// Segment `first`'s deck before any restart (the start drives) and its
/// kept nodes, at a run of `total` cycles.
fn seg_deck(
    cx: &Ctx,
    rails: &[Banked],
    fb: &FinBallast,
    (first, total): (usize, usize),
) -> (String, usize) {
    let (d, t) = (&cx.design, &cx.timing);
    let mut chain = seg::chain(Pattern::Random, false, (first, SEGMENT, total)).unwrap();
    cx.apply_cells(&mut chain);
    let body = cx.body(&chain, t);
    let own = coupled_deck(&body, d, t, rails).unwrap();
    let own = bbd::patch(&own, (d, t), rails, fb, (first, SEGMENT));
    let names = seg::bank_states(d, rails).len()
        + seg::block_states(&body).len()
        + bbd::ballast_states(rails, fb).len();
    (own, names)
}

fn fets(deck: &str) -> usize {
    deck.lines()
        .map(|l| l.trim_start().to_ascii_lowercase())
        .filter(|l| !l.starts_with('*') && !l.starts_with('.'))
        .filter(|l| {
            l.split_whitespace()
                .any(|t| t.starts_with("nmos") || t.starts_with("pmos"))
        })
        .count()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (reads stores; no ngspice)"]
fn gate2_precheck() {
    let ledger = Ledger::default();
    let blocks = vec![symtree_block(&ledger)];
    let cx = coupled_ctx();
    let (d, t) = (&cx.design, &cx.timing);
    let (p, fbc) = setup(&cx, &blocks);
    let start = fbc.rails(d, &p.rails).unwrap();
    let (own, names) = seg_deck(&cx, &start, &fbc, (0, 1536));
    let traps = d.res.len() - d.bank.harmonics().count();
    let est = seg::bytes(
        (start.len(), SEGMENT, traps),
        (names + 3 * start.len(), bc::STEPS),
    );
    let mut chain = seg::chain(Pattern::Random, false, (0, SEGMENT, 1536)).unwrap();
    cx.apply_cells(&mut chain);
    let block_fets = fets(&cx.body(&chain, t));
    eprintln!(
        "### coupled deck: block FETs {block_fets}, deck FETs {}, kept nodes {names}, estimate {:.3} GiB",
        fets(&own),
        est as f64 / f64::from(1 << 30)
    );
    assert_eq!(
        (block_fets, fets(&own)),
        (556, 684),
        "K = 1 SymTree block / deck FETs"
    );
    // the plan's prefix: every pre-restart deck the same at 1,536 and 2,048
    for first in (0..1536).step_by(SEGMENT) {
        assert_eq!(
            seg_deck(&cx, &start, &fbc, (first, 1536)).0,
            seg_deck(&cx, &start, &fbc, (first, 2048)).0,
            "segment from {first}"
        );
    }
    let p1536 = plan(&cx, 1536);
    assert_eq!(
        (p1536.bits, &p1536.codes[..]),
        (fbc.bits, &fbc.codes[..1537])
    );
    let model = recant_spice::bank_card_key::model_text(cx.bench.tools()).unwrap();
    let bench = recant_spice::bank_card_key::bench_fingerprint(&cx.bench.setup, cx.bench.tg.shift);
    let key = |deck: &str| {
        let spec = seg::KeySpec {
            pattern: Pattern::Random,
            deck,
            steps: bc::STEPS,
            tmax: recant_spice::bank_cosim_coupled::cosim_tmax(t.cycle(), cx.tmax(t), None),
            timing: t,
            first: 0,
            cond: cx.cond,
            bench,
            model: &model,
            uic: false,
        };
        (
            seg::key_with(&spec, true).unwrap(),
            seg::key(&spec).unwrap(),
        )
    };
    let (k0, k0v1) = key(&own);
    assert_eq!(k0, key(&seg_deck(&cx, &start, &fbc, (0, 2048)).0).0);
    assert_ne!(k0, k0v1);
    eprintln!(
        "### segment 0 key {k0} (v1 tag: {k0v1}); plan bits {}",
        fbc.bits
    );
    let (runs, fails) = check(&ledger);
    eprintln!("### ledger: {runs:?}");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// The derived-margin exits over `w` (every phase).
fn ex(d: &Design, r: &Looped, w: Range<usize>) -> sb::Exits {
    exits(d, &r.cycles, w, true)
}

/// Print the per-rail table over the windows of `cycles`.
fn rails_table(d: &Design, r: &Looped, cycles: usize, tail: Range<usize>) {
    let wins: Vec<Range<usize>> = [0..1024, 1024..1536, 1536..2048]
        .into_iter()
        .filter(|w| w.end <= cycles)
        .collect();
    let heads: Vec<String> = wins
        .iter()
        .map(|w| format!("exits {}–{}", w.start, w.end - 1))
        .collect();
    eprintln!(
        "| phase | held | {} | tail band % | tail |dV0| mV | tail k1 |amp| / ° | tail k3..9 |amp| / ° |",
        heads.join(" | ")
    );
    eprintln!("|---|---|{}---|---|---|---|", "---|".repeat(wins.len()));
    for (ph, c) in r.cycles.iter().enumerate() {
        let e: Vec<String> = wins
            .iter()
            .map(|w| {
                let x = exits(d, std::slice::from_ref(c), w.clone(), true);
                format!("{} ({} out)", x.total(), x.total_out())
            })
            .collect();
        let t = &c[tail.clone()];
        let band = worst(d, t).band;
        let dv0 = t
            .iter()
            .map(|y| (y.co.v[0].re - d.pick.vdd / 2.0).abs())
            .fold(0.0, f64::max);
        let (mut k1, mut kh) = ((0.0f64, 0.0f64), (0.0f64, 0.0f64));
        for y in t {
            for (k, a, p) in bc::errors(d, &y.co.v) {
                let w = if k == 1 { &mut k1 } else { &mut kh };
                *w = (w.0.max(a.abs()), w.1.max(p.abs()));
            }
        }
        eprintln!(
            "| φ{ph} | {:?} | {} | {:.3} | {:.3} | {:.4} / {:.3} | {:.4} / {:.3} |",
            r.held[ph],
            e.join(" | "),
            band * 100.0,
            dv0 * 1e3,
            k1.0,
            k1.1,
            kh.0,
            kh.1
        );
    }
}

/// Print the per-segment logic summary; whether every segment is
/// functional within its tolerances.
fn logic_table(r: &Looped) -> bool {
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

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn gate2_run() {
    let ledger = Ledger::default();
    let cycles = env_usize("RECANT_G2_CYCLES", 1536);
    assert!(cycles.is_multiple_of(LOOP.m) && cycles <= PLAN);
    let blocks = vec![symtree_block(&ledger)];
    let cx = coupled_ctx();
    let d = &cx.design;
    let (p, fbc) = setup(&cx, &blocks);
    let dir = store().join("bank-slow-block-symtree-g2");
    let clock = std::time::Instant::now();
    let r = sb::run_progress(&p, (&LOOP, &LAW), (cycles, SEED), &dir, |x| {
        status(d, x);
        if let Some(g) = &x.seg.logic {
            let (st, sw, tr, ru) = g.worst();
            let wu = g.worst_unit().map_or("-".into(), |u| u.name.clone());
            eprintln!(
                "### logic seg {}: functional {}, used {:.4} ({wu}); worst start {:.3e} swing {:.3e} track {:.3e} rule {:.3e}; peak {:.3} GiB",
                x.index,
                g.functional(),
                g.used(),
                st,
                sw,
                tr,
                ru,
                x.seg.meta.peak as f64 / f64::from(1 << 30)
            );
        }
        let _ = std::io::stderr().flush();
    })
    .unwrap();
    let wall = clock.elapsed().as_secs_f64();
    eprintln!(
        "### Gate 2: K = 1 SymTree, {cycles} cycles (plan {PLAN}), seed {SEED}, {wall:.1} s here"
    );
    let mut fails = segments(d, &r);
    let wins: Vec<Range<usize>> = (0..cycles)
        .step_by(256)
        .map(|a| a..(a + 256).min(cycles))
        .collect();
    margin_exits(d, &r, &wins, cycles);
    let tail = if cycles >= 1536 {
        1024..cycles.min(1536)
    } else {
        cycles / 2..cycles
    };
    rails_table(d, &r, cycles, tail.clone());
    if cycles > 1536 {
        eprintln!("### extension window 1536–{}:", cycles - 1);
        rails_table(d, &r, cycles, 1536..cycles);
    }
    let logic_ok = logic_table(&r);
    let h = harmonics(d, &r);
    let res = h.iter().map(|x| x.2.abs()).fold(0.0, f64::max);
    let jump = r
        .segments
        .iter()
        .filter_map(|s| s.jump)
        .map(|j| j.bank.max(j.block).max(j.ballast))
        .fold(0.0, f64::max);
    let seams = r
        .segments
        .iter()
        .filter(|s| s.first > 0 && !s.first.is_multiple_of(LOOP.m))
        .filter_map(|s| seam(d, &r.cycles, s.first))
        .map(|x| x.amp_ratio.max(x.deg_ratio))
        .fold(0.0, f64::max);
    let n = (r.ballast.len() * cycles) as f64;
    let del: f64 = r.ballast.iter().flatten().map(|y| y.delivered).sum();
    let rec: f64 = r.ballast.iter().flatten().map(|y| y.recovered).sum();
    let peak = r.segments.iter().map(|s| s.meta.peak).max().unwrap_or(0);
    let updates: usize = r.drives.iter().map(|x| x.len() - 1).sum();
    let e = sb::energy(d, (&LOOP, &COST), &r.cycles, updates);
    eprintln!(
        "### integrity: max |Σres/Σdel| {res:.2e}, worst .ic jump {jump:.2e} V, worst passive seam {seams:.2}x, ballast {:.2} fJ in / {:.2} fJ back / {:.3} fJ net per phase-cycle, peak {:.3} GiB, wall {:.2} h",
        fj(del / n),
        fj(rec / n),
        fj((del - rec) / n),
        peak as f64 / f64::from(1 << 30),
        wall / 3600.0
    );
    loop_energy(d, &r);
    fails.extend(ballast_checks(&r, &fbc, cycles));
    fails.extend(whole(&r, cycles));
    fails.extend(check(&ledger).1);
    fails.extend(recant_spice::ngspice::audit().1);
    // the pre-registered rule (at the run's last cycle)
    let integrity = fails.is_empty() && res <= 1e-4 && jump <= 1e-6 && seams <= 3.0;
    let late = |w: Range<usize>| match w.start < w.end && cycles >= 1536 {
        true => bad(&ex(d, &r, w)),
        false => 0,
    };
    let o = Outcome {
        cycles,
        held: r.held.clone(),
        exits: (late(1024..1536), late(1280..1536), late(1536..cycles)),
        logic: logic_ok,
        eta: (e.eta[1][0], e.eta[1][1]),
        integrity,
    };
    eprintln!(
        "### GATE 2 VERDICT: {} (held by 1023: {}/8, departures 1024–1535 {}, 1280–1535 {}, 1536– {}, logic {logic_ok}, η high-loop {:.5}/{:.5}, integrity {integrity})",
        verdict(&o),
        held_by(&o.held, 1023),
        o.exits.0,
        o.exits.1,
        o.exits.2,
        o.eta.0,
        o.eta.1
    );
    if cycles > 1536 {
        let x = ex(d, &r, 1536..cycles);
        eprintln!(
            "### extension 1536–{}: exits {} ({} out), held {}/8",
            cycles - 1,
            x.total(),
            x.total_out(),
            held_by(&r.held, cycles - 1)
        );
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
