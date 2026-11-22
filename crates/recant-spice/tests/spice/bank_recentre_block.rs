//! Step 4 of issue #510, item 1: does the 8-phase block confirm the
//! target that a CELL BENCH search found on the pick's own `SRAM` device
//! (`bank_target::SEARCHED_060`, `SEARCHED_070`)? It does not, at either
//! pick. No target was searched on the rail alone or on the block. The block of the pick's
//! context (its `SRAM` devices and the block's card, median wiring, TT
//! 25 °C) runs at nominal and at the target, like for like, on 3 data
//! seeds the search never saw (`Pattern::Seeded(1..=3)`) and on
//! `Pattern::Random` (`Δkept/D` on all 4); #142's block `G` on `Random`
//! only, with `η` from the coupled 8-phase deck at each wave. The pass rule is in the run notes (step 4), written
//! before these runs. Run with
//! `cargo test --release -p recant-spice --test bank_recentre_block -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::C_REF;
use recant_spice::bank_block_control::FLOOR;
use recant_spice::bank_card_key::{KEPT, model_text};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_one_mhz as om;
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_target::{self as bt, Params};
use recant_spice::bank_trap_cap::{CONTACT_OHM_FIN, DEFAULT_BANK};
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use recant_spice::bank_trap_g::GBase;
use recant_spice::bank_trap_rails as rl;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::lal2_chain_jobs::fingerprint;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

/// The data patterns: 3 new seeds and `Random`.
const PATTERNS: [Pattern; 4] = [
    Pattern::Seeded(1),
    Pattern::Seeded(2),
    Pattern::Seeded(3),
    Pattern::Random,
];

/// Every source group's net energy per cycle of a block run, J (rails,
/// helper clamps, gated inputs, extra, supply).
fn groups(b: &Block) -> f64 {
    let o = &b.outcome;
    [o.clocks, o.clamps, o.gated, o.extra, o.supply]
        .iter()
        .map(|f| f.net())
        .sum::<f64>()
        / o.cycles as f64
}

fn span(g: [[f64; 2]; 2]) -> String {
    format!(
        "×{:.4}–{:.4} / ×{:.4}–{:.4}",
        g[0][0], g[0][1], g[1][0], g[1][1]
    )
}

/// One pick's confirmation.
#[derive(Debug)]
struct Confirm {
    /// Per pattern: the target passes the logic check; Δkept/D; every
    /// source's Δ/D.
    per: Vec<(Pattern, bool, f64, f64)>,
    /// `G` at nominal and at the target (Random).
    g: [[[f64; 2]; 2]; 2],
    /// η at nominal and at the target, both drivers' ranges.
    eta: [[[f64; 2]; 2]; 2],
    /// The target's block over nominal's (Random): delivered, kept.
    ratio: (f64, f64),
}

impl Confirm {
    /// The step-4 rule: (a) logic, (b) Δkept/D ≤ −FLOOR on every pattern,
    /// (c) the target's G low end at or above nominal's at both drivers.
    fn passes(&self) -> [bool; 3] {
        [
            self.per.iter().all(|p| p.1),
            self.per.iter().all(|p| p.2 <= -FLOOR),
            (0..2).all(|d| self.g[1][d][0] >= self.g[0][d][0]),
        ]
    }
}

fn confirm(pick: usize, target: Params, bench_gain: f64) -> Confirm {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
    assert_eq!(
        fingerprint(&model_text(plain.bench.tools()).unwrap()),
        KEPT[0].1,
        "the block's card"
    );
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
    let bank = if pick == 1 {
        &CORNER_SAFE_BANK
    } else {
        &DEFAULT_BANK
    };
    let e = TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, bank, false).unwrap();
    let tb = bt::bank_of(&target);
    let tt = plain.timing.with_shape(Shape::Harmonic(tb));
    let label = plain.design.pick.name;
    // nominal and target, one pattern per call of 2
    let mut runs = Vec::new();
    for p in PATTERNS {
        let t0 = std::time::Instant::now();
        let b = plain
            .blocks_at(COSIM.as_ref(), p, &[plain.timing, tt])
            .unwrap();
        eprintln!(
            "    {label} {}: 2 blocks, {:.0} s",
            p.name(),
            t0.elapsed().as_secs_f64()
        );
        runs.push((p, b));
    }
    let mut per = Vec::new();
    eprintln!("### {label}: target {target:?}");
    eprintln!(
        "  | pattern | logic (nominal / target) | Δkept/D (pt) | every source Δ/D (pt) | kept/D nominal (pt) |"
    );
    for (p, b) in &runs {
        let ((dn, kn), (_, kt)) = (rl::block_energy(&b[0]), rl::block_energy(&b[1]));
        let dk = (kt - kn) / dn;
        let all = (groups(&b[1]) - groups(&b[0])) / dn;
        let seed = match p {
            Pattern::Seeded(s) => format!("seed {s}"),
            _ => p.name().into(),
        };
        eprintln!(
            "  | {seed} | {} / {} | {:+.4} | {:+.4} | {:.4} |",
            b[0].outcome.functional(),
            b[1].outcome.functional(),
            100.0 * dk,
            100.0 * all,
            100.0 * kn / dn
        );
        per.push((*p, b[1].outcome.functional(), dk, all));
    }
    // G: the nominal's base and η, the target's η from its own coupled deck
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let rn = &runs[3].1;
    let (del0, kept0) = rl::block_energy(block_of(&blks, Pattern::Random));
    assert!((kept0 - e.kept0).abs() < 1e-24 && (del0 - e.del0).abs() < 1e-24);
    assert!(
        (rl::block_energy(&rn[0]).1 - kept0).abs() < 1e-24,
        "the stored base"
    );
    let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let mut tc = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
    tc.design = e.trapped.clone();
    let rt = ph::measure(&tc, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let mut tct = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
    tct.design = e.trapped.clone();
    tct.design.bank = tb;
    tct.timing = tt;
    let t0 = std::time::Instant::now();
    let rtt = ph::measure(
        &tct,
        COSIM.as_ref(),
        &[rn[1].clone()],
        &[Pattern::Random],
        6,
    )
    .unwrap();
    eprintln!(
        "    {label}: the target's coupled deck {:.0} s",
        t0.elapsed().as_secs_f64()
    );
    let dr = [Drivers::Each, Drivers::Shared];
    let eta = |d, cy, x| ph::of_rails(d, cy, x).eta;
    let gb = GBase {
        base: dr.map(|x| cost::loss_per_op(kept0, del0, eta(&e.ctx.design, &rp[0].cycles, x))),
        eta: dr.map(|x| eta(&e.trapped, &rt[0].cycles, x)),
        kept0,
        del0,
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
    };
    let gt = GBase {
        eta: dr.map(|x| eta(&tct.design, &rtt[0].cycles, x)),
        ..gb
    };
    let (dt, kt) = rl::block_energy(&rn[1]);
    let g = [gb.g(kept0, del0, 0.0), gt.g(kt, dt, 0.0)];
    let c = Confirm {
        per,
        g,
        eta: [gb.eta, gt.eta],
        ratio: (dt / del0, kt / kept0),
    };
    eprintln!(
        "  η nominal {:?}, target {:?}; block G nominal {}, target {}; bench ΔE/D {:+.4} pt",
        c.eta[0],
        c.eta[1],
        span(g[0]),
        span(g[1]),
        100.0 * bench_gain
    );
    let mean = c.per.iter().map(|p| p.2).sum::<f64>() / c.per.len() as f64;
    eprintln!(
        "  block Δkept/D mean {:+.4} pt = {:+.3}× the bench's; rule (a, b, c): {:?}; the target's block over nominal's (Random): delivered ×{:.3}, kept ×{:.3}",
        100.0 * mean,
        mean / bench_gain,
        c.passes(),
        c.ratio.0,
        c.ratio.1
    );
    c
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_block_rejects_the_cell_bench_target_one_mhz() {
    let c = confirm(1, bt::SEARCHED_060, -0.006983);
    // the block does not confirm the bench (its −0.698 pt): the kept
    // energy rises +0.040–0.041 pt on every pattern, G (Random) falls at
    // both drivers, mostly through the larger 9th: delivered ×1.085, kept
    // ×1.009; the logic holds. The pick keeps the nominal target.
    judge(
        &c,
        (1.085, 1.009),
        (0.000403, 0.000408),
        [[0.9664, 0.9765], [0.9630, 0.9655]],
        [[0.9331, 0.9409], [0.9194, 0.9269]],
    );
}

/// Step 4's verdict as measured: the rule fails on (b) and (c), the
/// target's delivered and kept over nominal's (`ratio`, to 5e-4), every
/// pattern's Δkept/D in `dk`, and the G spans (nominal, target) to 1e-4.
fn judge(c: &Confirm, ratio: (f64, f64), dk: (f64, f64), g0: [[f64; 2]; 2], g1: [[f64; 2]; 2]) {
    assert_eq!(c.passes(), [true, false, false], "{c:?}");
    assert!(
        (c.ratio.0 - ratio.0).abs() < 5e-4 && (c.ratio.1 - ratio.1).abs() < 5e-4,
        "{:?}",
        c.ratio
    );
    assert_eq!(c.per.len(), 4);
    assert!(
        c.per
            .iter()
            .all(|p| p.2 >= dk.0 && p.2 <= dk.1 && p.3 > 0.0),
        "{c:?}"
    );
    let near = |a: [[f64; 2]; 2], b: [[f64; 2]; 2]| {
        (0..2).all(|d| (0..2).all(|k| (a[d][k] - b[d][k]).abs() < 1e-4))
    };
    assert!(near(c.g[0], g0) && near(c.g[1], g1), "{:?}", c.g);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_block_rejects_the_cell_bench_target_ten_mhz() {
    let c = confirm(0, bt::SEARCHED_070, -0.007117);
    // the same at 10 MHz: +0.120–0.124 pt against the bench's −0.712 pt;
    // delivered ×1.102, kept ×1.089
    judge(
        &c,
        (1.102, 1.089),
        (0.001200, 0.001240),
        [[0.9432, 0.9639], [0.9343, 0.9402]],
        [[0.8626, 0.9361], [0.8153, 0.8226]],
    );
}
