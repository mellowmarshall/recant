//! Step 4 of issue #514: on the 8-phase block, how much of the bank's
//! extra kept energy over the trapezoid follows the gate drives? The block
//! of the `1 MHz` pick's context (`SRAM 0.60 V`, the block's kept card,
//! median wiring, TT 25 °C) drives its helper clamps, its driven inputs and
//! its extra sources with ideal sources built from a wave; here that wave
//! is set apart from the clocks' (`Ctx::gates`). Four decks per data
//! pattern (`Seeded(1..=3)`, `Random`): (a) clocks and gate drives on the
//! bank (the stored nominal block), (b) clocks on the bank and gate drives
//! on the trapezoid, (c) the reverse, (d) both on the trapezoid. #142's
//! block `G` for (b) on `Random`, with `η` from the coupled 8-phase deck
//! whose gate drives are on the trapezoid too. The pass rule is in the run
//! notes, written before these runs. Also the block step check of step 1:
//! (a) and (d) on `Random` at `ramp / 80`, and (review, R6) a steady
//! window: one wave more, so the measured cycles end before the run (two
//! driven inputs lack the next wave's pulse in the run's last cycle). Run with
//! `cargo test --release -p recant-spice --test bank_gate_drives_block -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::C_REF;
use recant_spice::bank_block_control::FLOOR;
use recant_spice::bank_card_key::model_text;
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_one_mhz as om;
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_step::kept_card;
use recant_spice::bank_trap_cap::CONTACT_OHM_FIN;
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use recant_spice::bank_trap_g::GBase;
use recant_spice::bank_trap_rails as rl;
use recant_spice::clocks::{Shape, TICKS, Timing};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

const PATTERNS: [Pattern; 4] = [
    Pattern::Seeded(1),
    Pattern::Seeded(2),
    Pattern::Seeded(3),
    Pattern::Random,
];

/// Every source group's net energy per cycle of a block run, J.
fn groups(b: &Block) -> f64 {
    let o = &b.outcome;
    [o.clocks, o.clamps, o.gated, o.extra, o.supply]
        .iter()
        .map(|f| f.net())
        .sum::<f64>()
        / o.cycles as f64
}

/// A pattern's label: its seed, or its name.
fn name(p: Pattern) -> String {
    match p {
        Pattern::Seeded(s) => format!("seed {s}"),
        _ => p.name().into(),
    }
}

/// The pick's context with the gate drives on `gates` (`None`: the clocks').
fn ctx(pick: usize, gates: Option<Timing>) -> Ctx {
    let mut c = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    kept_card(&model_text(c.bench.tools()).unwrap()).unwrap();
    c.gates = gates;
    c
}

/// The four blocks of pattern `p`: (a), (b), (c), (d).
fn four(pick: usize, p: Pattern) -> [Block; 4] {
    let plain = ctx(pick, None);
    let (bank, trap) = (plain.timing, plain.timing.with_shape(Shape::Trapezoid));
    let t0 = std::time::Instant::now();
    let ad = plain.blocks_at(COSIM.as_ref(), p, &[bank, trap]).unwrap();
    // (b) and (c) at once: 2 ngspice runs
    let (b, c) = std::thread::scope(|s| {
        let hb = s.spawn(recant_meter::carry(move || {
            ctx(pick, Some(trap)).blocks_at(COSIM.as_ref(), p, &[bank])
        }));
        let hc = s.spawn(recant_meter::carry(move || {
            ctx(pick, Some(bank)).blocks_at(COSIM.as_ref(), p, &[trap])
        }));
        (hb.join().unwrap().unwrap(), hc.join().unwrap().unwrap())
    });
    eprintln!(
        "    {} {}: 4 blocks, {:.0} s",
        plain.design.pick.name,
        name(p),
        t0.elapsed().as_secs_f64()
    );
    [ad[0].clone(), b[0].clone(), c[0].clone(), ad[1].clone()]
}

/// Per pattern: the four blocks' logic, kept and every source group, J per
/// cycle; `D` (the nominal block's delivered).
struct Row {
    p: Pattern,
    logic: [bool; 4],
    kept: [f64; 4],
    all: [f64; 4],
    d: f64,
}

impl Row {
    /// (b) − (a), (d) − (a), (c) − (a), the interaction, fractions of `D`.
    fn terms(&self, x: &[f64; 4]) -> [f64; 4] {
        let k = x.map(|y| y / self.d);
        [
            k[1] - k[0],
            k[3] - k[0],
            k[2] - k[0],
            k[0] - k[1] - k[2] + k[3],
        ]
    }
}

/// The rule of the run notes on the kept terms of every pattern: "carry"
/// when (b) − (a) ≤ −FLOOR and at least half of (d) − (a) on every pattern,
/// "do not" when |(b) − (a)| < FLOOR on every pattern, else "mixed".
fn verdict(rows: &[Row]) -> &'static str {
    let t: Vec<[f64; 4]> = rows.iter().map(|r| r.terms(&r.kept)).collect();
    if t.iter().all(|x| x[0] <= -FLOOR && x[0] <= 0.5 * x[1]) {
        "the gate drives carry the block's extra loss"
    } else if t.iter().all(|x| x[0].abs() < FLOOR) {
        "the gate drives do not carry it"
    } else {
        "mixed"
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_gate_drives_on_the_block_one_mhz() {
    let pick = 1;
    let mut rows = Vec::new();
    let mut randoms = None;
    for p in PATTERNS {
        let bl = four(pick, p);
        let (d, _) = rl::block_energy(&bl[0]);
        rows.push(Row {
            p,
            logic: std::array::from_fn(|k| bl[k].outcome.functional()),
            kept: std::array::from_fn(|k| rl::block_energy(&bl[k]).1),
            all: std::array::from_fn(|k| groups(&bl[k])),
            d,
        });
        if p == Pattern::Random {
            randoms = Some(bl);
        }
    }
    eprintln!("### 1 MHz block: points of D (the nominal block's delivered)");
    eprintln!(
        "  | pattern | logic (a, b, c, d) | kept (a) | (b) − (a) | (d) − (a) | (c) − (a) | interaction | every source: (b) − (a) | (d) − (a) |"
    );
    for r in &rows {
        let (k, a) = (r.terms(&r.kept), r.terms(&r.all));
        eprintln!(
            "  | {} | {:?} | {:.4} | {:+.4} | {:+.4} | {:+.4} | {:+.4} | {:+.4} | {:+.4} |",
            name(r.p),
            r.logic,
            100.0 * r.kept[0] / r.d,
            100.0 * k[0],
            100.0 * k[1],
            100.0 * k[2],
            100.0 * k[3],
            100.0 * a[0],
            100.0 * a[1]
        );
    }
    eprintln!("  rule: {}", verdict(&rows));
    // the pinned terms (4 decimals) and the rule's verdict
    let pinned = recant_spice::bank_gate_drives::BLOCK;
    for (k, r) in rows.iter().enumerate() {
        let t = r.terms(&r.kept);
        for (i, j) in [(0, 0), (1, 1), (2, 2)] {
            assert!(
                (100.0 * t[i] - pinned[j][k]).abs() <= 5.1e-5,
                "{}: {t:?}",
                name(r.p)
            );
        }
        assert!(r.logic.iter().all(|x| *x), "{}", name(r.p));
    }
    assert_eq!(verdict(&rows), "the gate drives do not carry it");
    // G on Random: (a) the stored design figure, (b) with η from its own coupled deck
    let bl = randoms.unwrap();
    let es = etas(pick);
    let (del0, kept0) = es.random;
    assert!(
        (rl::block_energy(&bl[0]).1 - kept0).abs() < 1e-24,
        "the stored base"
    );
    let ga = es.g_base(kept0, del0);
    let mut tb = ctx(pick, Some(es.timing.with_shape(Shape::Trapezoid)));
    tb.design = es.trapped.clone();
    let t0 = std::time::Instant::now();
    let rb = ph::measure(&tb, COSIM.as_ref(), &[bl[1].clone()], &[Pattern::Random], 6).unwrap();
    eprintln!(
        "    the coupled deck with trapezoid gate drives: {:.0} s",
        t0.elapsed().as_secs_f64()
    );
    let gb = GBase {
        eta: DRIVERS.map(|x| ph::of_rails(&tb.design, &rb[0].cycles, x).eta),
        ..ga
    };
    let (db, kb) = rl::block_energy(&bl[1]);
    let g = [ga.g(kept0, del0, 0.0), gb.g(kb, db, 0.0)];
    for (got, want) in g.iter().zip(recant_spice::bank_gate_drives::BLOCK_G) {
        for d in 0..2 {
            for k in 0..2 {
                assert!((got[d][k] - want[d][k]).abs() < 5.1e-5, "{g:?}");
            }
        }
    }
    eprintln!(
        "  Random: η (a) {:?}, (b) {:?}; block G (a) {:?}, (b) {:?}; (b) over (a): delivered ×{:.4}, kept ×{:.4}",
        ga.eta,
        gb.eta,
        g[0],
        g[1],
        db / del0,
        kb / kept0
    );
}

const DRIVERS: [Drivers; 2] = [Drivers::Each, Drivers::Shared];

/// The stored `η` of the pick's design figure: the untrapped and the
/// trapped coupled decks on `Random` (ramp/40 blocks), and what `G` needs.
struct Etas {
    untrapped: [[f64; 2]; 2],
    trapped_eta: [[f64; 2]; 2],
    trapped: recant_spice::bank::Design,
    ct_v2: f64,
    timing: Timing,
    /// The stored `Random` block: delivered, kept per cycle, J.
    random: (f64, f64),
}

impl Etas {
    /// #142's `G` base at the base block's `kept0` and `del0`.
    fn g_base(&self, kept0: f64, del0: f64) -> GBase {
        GBase {
            base: [0, 1].map(|x| cost::loss_per_op(kept0, del0, self.untrapped[x])),
            eta: self.trapped_eta,
            kept0,
            del0,
            ct_v2: self.ct_v2,
        }
    }
}

fn etas(pick: usize) -> Etas {
    let plain = ctx(pick, None);
    let vdd = plain.design.pick.vdd;
    let sw = tco::measure_corner_switch(
        plain.bench.tools(),
        &plain.bench.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        25.0,
        Some(STORE.as_ref()),
    )
    .unwrap()
    .sw;
    let e =
        TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, &CORNER_SAFE_BANK, false).unwrap();
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let mut tc = ctx(pick, None);
    tc.design = e.trapped.clone();
    let rt = ph::measure(&tc, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    Etas {
        untrapped: DRIVERS.map(|x| ph::of_rails(&e.ctx.design, &rp[0].cycles, x).eta),
        trapped_eta: DRIVERS.map(|x| ph::of_rails(&e.trapped, &rt[0].cycles, x).eta),
        trapped: e.trapped.clone(),
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
        timing: plain.timing,
        random: rl::block_energy(block_of(&blks, Pattern::Random)),
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_block_at_half_the_step_one_mhz() {
    let plain = ctx(1, None);
    let (bank, trap) = (plain.timing, plain.timing.with_shape(Shape::Trapezoid));
    let base = plain
        .blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
        .unwrap();
    let mut half = ctx(1, None);
    half.steps_per_ramp = Some(80.0);
    let t0 = std::time::Instant::now();
    let h = half
        .blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
        .unwrap();
    eprintln!(
        "    2 blocks at ramp/80: {:.0} s",
        t0.elapsed().as_secs_f64()
    );
    let d = rl::block_energy(&base[0]).0;
    eprintln!("### 1 MHz block, Random: kept / D (points) at ramp/40 and ramp/80");
    for (name, k) in [("bank", 0), ("trapezoid", 1)] {
        let (a, b) = (rl::block_energy(&base[k]), rl::block_energy(&h[k]));
        eprintln!(
            "  | {name} | kept {:.4} → {:.4} ({:+.4}) | delivered {:.4} → {:.4} | logic {} / {} |",
            100.0 * a.1 / d,
            100.0 * b.1 / d,
            100.0 * (b.1 - a.1) / d,
            100.0 * a.0 / d,
            100.0 * b.0 / d,
            base[k].outcome.functional(),
            h[k].outcome.functional()
        );
    }
    // [model] G of the nominal block at each step, η from the stored
    // coupled decks (fed by the ramp/40 blocks) at both
    let es = etas(1);
    let gs: Vec<[[f64; 2]; 2]> = [&base[0], &h[0]]
        .iter()
        .map(|b| {
            let (del, kept) = rl::block_energy(b);
            es.g_base(kept, del).g(kept, del, 0.0)
        })
        .collect();
    eprintln!(
        "  [model] block G (Each, Shared) at ramp/40 {:?}, at ramp/80 {:?}",
        gs[0], gs[1]
    );
    let x = |v: &[Block]| (rl::block_energy(&v[0]).1 - rl::block_energy(&v[1]).1) / d;
    let (moved, extra) = recant_spice::bank_gate_drives::BLOCK_HALF;
    for k in 0..2 {
        let m = (rl::block_energy(&h[k]).1 - rl::block_energy(&base[k]).1) / d;
        assert!((100.0 * m - moved[k]).abs() <= 5.1e-5, "{m}");
        assert!(h[k].outcome.functional());
    }
    assert!(
        (100.0 * x(&base) - extra[0]).abs() <= 5.1e-5 && (100.0 * x(&h) - extra[1]).abs() <= 5.1e-5
    );
    eprintln!(
        "  the bank's extra kept over the trapezoid: {:+.4} pt at ramp/40, {:+.4} pt at ramp/80",
        100.0 * x(&base),
        100.0 * x(&h)
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_block_on_a_steady_window_one_mhz() {
    // the code's block run ends with its window: two driven inputs lack the
    // next wave's pulse there (bank_cosim_jobs' Tier 1 test); one wave more
    // puts the window one cycle before the run's end (R6 of the run notes)
    let plain = ctx(1, None);
    let (bank, trap) = (plain.timing, plain.timing.with_shape(Shape::Trapezoid));
    let base = plain
        .blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
        .unwrap();
    let mut steady = ctx(1, None);
    steady.after_waves = 1;
    let t0 = std::time::Instant::now();
    let s = steady
        .blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
        .unwrap();
    eprintln!("    2 steady blocks: {:.0} s", t0.elapsed().as_secs_f64());
    let d = rl::block_energy(&base[0]).0;
    eprintln!(
        "### 1 MHz block, Random, ramp/40: the code's window against a steady window (points of D)"
    );
    let mut kept = [[0.0; 2]; 2];
    for (k, name) in ["bank", "trapezoid"].iter().enumerate() {
        let (a, b) = (rl::block_energy(&base[k]), rl::block_energy(&s[k]));
        kept[k] = [a.1 / d, b.1 / d];
        eprintln!(
            "  | {name} | kept {:.4} → {:.4} ({:+.4}) | delivered {:.4} → {:.4} | logic {} / {} |",
            100.0 * a.1 / d,
            100.0 * b.1 / d,
            100.0 * (b.1 - a.1) / d,
            100.0 * a.0 / d,
            100.0 * b.0 / d,
            base[k].outcome.functional(),
            s[k].outcome.functional()
        );
        assert!(s[k].outcome.functional());
    }
    // [model] G of the nominal block on each window, η from the stored decks
    let es = etas(1);
    let gs: Vec<[[f64; 2]; 2]> = [&base[0], &s[0]]
        .iter()
        .map(|b| {
            let (del, kept) = rl::block_energy(b);
            es.g_base(kept, del).g(kept, del, 0.0)
        })
        .collect();
    eprintln!(
        "  bank − trapezoid kept: {:+.4} pt (code's window), {:+.4} pt (steady); [model] G code's window {:?}, steady {:?}",
        100.0 * (kept[0][0] - kept[1][0]),
        100.0 * (kept[0][1] - kept[1][1]),
        gs[0],
        gs[1]
    );
    recant_spice::bank_gate_drives::check_block_steady(kept, [gs[0], gs[1]]).unwrap();
}
