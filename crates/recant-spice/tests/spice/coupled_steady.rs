//! Step 1 of issue #520: the coupled 8-phase decks' `η` on a steady
//! window, and #142's block `G` with it. The code's coupled run
//! (`bank_phases::measure`, 6 waves) ends with its window, where two driven
//! inputs lack the next wave's pulse (`coupled_steady`'s Tier 1 tests). The
//! steady window is the same cycles `1 … 6` of a run one wave longer
//! (`bank_phases::measure_window(.., (6, 1))`), like for like: the same
//! context, card, traps, pattern (`Random`), rails and step as #142's
//! design `G` (`tests/bank_recentre_block.rs`). The rules (R1–R5) are in
//! the run notes, written before these runs. Nothing here changes a stage-2
//! input or `G`. Run with
//! `cargo test --release -p recant-spice --test coupled_steady -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::C_REF;
use recant_spice::bank_card_key::{KEPT, model_text};
use recant_spice::bank_cosim::{CoCycle, Pattern};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_cosim_run::BLOCK_WAVES;
use recant_spice::bank_one_mhz as om;
use recant_spice::bank_phases::{self as ph, Drivers, Eight};
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::{CONTACT_OHM_FIN, DEFAULT_BANK};
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use recant_spice::bank_trap_g::GBase;
use recant_spice::bank_trap_rails as rl;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::coupled_steady as cs;
use recant_spice::lal2_chain_jobs::fingerprint;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
const DRIVERS: [Drivers; 2] = [Drivers::Each, Drivers::Shared];

/// The pick's context at one ngspice thread, on the block's kept card.
fn ctx(pick: usize) -> Ctx {
    let mut c = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    assert_eq!(
        fingerprint(&model_text(c.bench.tools()).unwrap()),
        KEPT[0].1,
        "the block's card"
    );
    c.threads = 1;
    c
}

/// η per driver (`[Each, Shared]`, each `[low, high]` over the drive
/// efficiency) of `cycles` on design `d`.
fn eta(d: &recant_spice::bank::Design, cycles: &[Vec<CoCycle>]) -> [[f64; 2]; 2] {
    DRIVERS.map(|x| ph::of_rails(d, cycles, x).eta)
}

/// The per-cycle η (Each, low end) of `e`'s cycles `1 …`.
fn per_cycle(d: &recant_spice::bank::Design, e: &Eight) -> Vec<f64> {
    (0..e.cycles[0].len())
        .map(|c| {
            let one: Vec<Vec<CoCycle>> = e.cycles.iter().map(|r| vec![r[c].clone()]).collect();
            ph::of_rails(d, &one, Drivers::Each).eta[0]
        })
        .collect()
}

/// The balance of `e` (supplied − lost − delivered − stored change): per
/// rail its sum over the window over the window's motional loss (as
/// `tests/bank_cosim.rs` prints it), and per cycle over that cycle's
/// delivered energy; the largest of each.
fn worst_residual(e: &Eight) -> (f64, f64) {
    let window = e
        .cycles
        .iter()
        .map(|r| {
            let (x, m) = r
                .iter()
                .fold((0.0, 0.0), |a, y| (a.0 + y.residual(), a.1 + y.res));
            (x / m).abs()
        })
        .fold(0.0, f64::max);
    let cycle = e
        .cycles
        .iter()
        .flatten()
        .map(|y| (y.residual() / y.delivered).abs())
        .fold(0.0, f64::max);
    (window, cycle)
}

/// One pick's decks: the context, the trapped design, the stored blocks.
struct Pick {
    plain: Ctx,
    trapped: Ctx,
    blocks: Vec<Block>,
    kept0: f64,
    del0: f64,
}

fn pick(i: usize) -> Pick {
    let plain = ctx(i);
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
    let bank = if i == 1 {
        &CORNER_SAFE_BANK
    } else {
        &DEFAULT_BANK
    };
    let e = TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, bank, false).unwrap();
    let blocks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let (kept0, del0) = (e.kept0, e.del0);
    let mut trapped = ctx(i);
    trapped.design = e.trapped.clone();
    Pick {
        plain,
        trapped,
        blocks,
        kept0,
        del0,
    }
}

impl Pick {
    /// The plain and the trapped coupled decks on the window `after`
    /// waves before the run's end (`0`: the code's), 2 runs at once.
    fn decks(&self, after: usize) -> [Eight; 2] {
        let b = &self.blocks;
        let (p, t) = std::thread::scope(|s| {
            let run = |cx: &'_ Ctx| {
                ph::measure_window(cx, COSIM.as_ref(), b, &[Pattern::Random], (6, after))
                    .map(|mut v| v.remove(0))
            };
            let hp = s.spawn(recant_meter::carry(move || run(&self.plain)));
            let ht = s.spawn(recant_meter::carry(move || run(&self.trapped)));
            (hp.join().unwrap().unwrap(), ht.join().unwrap().unwrap())
        });
        [p, t]
    }

    /// #142's `G` (`[Each, Shared]` spans) from the plain deck's η (the
    /// base) and the trapped deck's (η′, no extra trap loss).
    fn g(&self, plain: [[f64; 2]; 2], trapped: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
        let vdd = self.plain.design.pick.vdd;
        GBase {
            base: plain.map(|e| cost::loss_per_op(self.kept0, self.del0, e)),
            eta: trapped,
            kept0: self.kept0,
            del0: self.del0,
            ct_v2: TICKS as f64 * (self.trapped.design.c0() + C_REF) * vdd * vdd,
        }
        .g(self.kept0, self.del0, 0.0)
    }
}

fn span(g: [[f64; 2]; 2]) -> String {
    format!(
        "Each ×{:.4}–{:.4}, Shared ×{:.4}–{:.4}",
        g[0][0], g[0][1], g[1][0], g[1][1]
    )
}

/// Step 1 at pick `i`: the stored and the steady window, η, η′ and `G`;
/// returns `[stored, steady]` × `[plain, trapped]` η and both `G`s.
fn step_one(i: usize) -> cs::Window {
    let p = pick(i);
    let label = p.plain.design.pick.name;
    let old = p.decks(0);
    eprintln!("    {label}: the code's decks read");
    let t0 = std::time::Instant::now();
    let new = p.decks(1);
    eprintln!(
        "    {label}: the steady decks {:.0} s",
        t0.elapsed().as_secs_f64()
    );
    let designs = [&p.plain.design, &p.trapped.design];
    let w = cs::Window {
        eta: [0, 1].map(|k| {
            let runs = if k == 0 { &old } else { &new };
            [0, 1].map(|x| eta(designs[x], &runs[x].cycles))
        }),
        g: [0, 1].map(|k| {
            let runs = if k == 0 { &old } else { &new };
            p.g(
                eta(designs[0], &runs[0].cycles),
                eta(designs[1], &runs[1].cycles),
            )
        }),
    };
    eprintln!(
        "### {label}, Random: η (Each lo–hi / Shared lo–hi) on the stored window → the steady window"
    );
    for (x, name) in ["plain (G's base)", "trapped (η′)"].iter().enumerate() {
        let (a, b) = (w.eta[0][x], w.eta[1][x]);
        eprintln!(
            "  | {name} | {:.6}–{:.6} / {:.6}–{:.6} | {:.6}–{:.6} / {:.6}–{:.6} | Δ {:+.2e} {:+.2e} / {:+.2e} {:+.2e} |",
            a[0][0],
            a[0][1],
            a[1][0],
            a[1][1],
            b[0][0],
            b[0][1],
            b[1][0],
            b[1][1],
            b[0][0] - a[0][0],
            b[0][1] - a[0][1],
            b[1][0] - a[1][0],
            b[1][1] - a[1][1]
        );
        let (pa, pb) = (
            per_cycle(designs[x], &old[x]),
            per_cycle(designs[x], &new[x]),
        );
        eprintln!(
            "    per cycle (Each, low): stored {:?}; steady {:?}",
            pa.iter().map(|v| format!("{v:.6}")).collect::<Vec<_>>(),
            pb.iter().map(|v| format!("{v:.6}")).collect::<Vec<_>>()
        );
        for e in [&old[x], &new[x]] {
            assert!(e.outcome.functional(), "{name}: logic");
            assert_eq!(
                e.cycles.iter().map(Vec::len).collect::<Vec<_>>(),
                vec![6; TICKS]
            );
            let (w, c) = worst_residual(e);
            eprintln!(
                "    balance residual: {w:.2e} of the window's motional loss (worst rail), {c:.2e} of a cycle's delivered energy (worst cycle)"
            );
            assert!(
                w < cs::RESIDUAL[0] && c < cs::RESIDUAL[1],
                "{name}: balance {w:e} {c:e}"
            );
        }
    }
    eprintln!(
        "  G stored window {}; steady window {}",
        span(w.g[0]),
        span(w.g[1])
    );
    w
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_coupled_decks_on_a_steady_window_ten_mhz() {
    judge(&step_one(0), 0);
}

/// R3 on pick `i`: the stored window gives the kept `G`; the moves of η
/// and `G` are the pinned ones; `G` on the steady window is the kept one
/// within the pins' `1e-4`.
fn judge(w: &cs::Window, i: usize) {
    eprintln!("{w:?}");
    assert!(
        cs::near(w.g[0], cs::KEPT_G[i], 1e-4),
        "the kept G {:?}",
        w.g[0]
    );
    assert!(
        cs::near(w.g[1], cs::KEPT_G[i], 1e-4),
        "the steady G {:?}",
        w.g[1]
    );
    let d = |f: &dyn Fn(usize, usize) -> f64| {
        (0..2)
            .flat_map(|x| (0..2).map(move |y| (x, y)))
            .map(|(x, y)| f(x, y).abs())
            .fold(0.0, f64::max)
    };
    let m = [
        d(&|x, y| w.eta[1][0][x][y] - w.eta[0][0][x][y]),
        d(&|x, y| w.eta[1][1][x][y] - w.eta[0][1][x][y]),
        d(&|x, y| w.g[1][x][y] - w.g[0][x][y]),
    ];
    eprintln!(
        "  largest move: η plain {:.3e}, η′ {:.3e}, G {:.3e}",
        m[0], m[1], m[2]
    );
    assert!(cs::same_move(m, cs::MOVE[i]), "{m:?}");
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_coupled_decks_on_a_steady_window_one_mhz() {
    judge(&step_one(1), 1);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_run_to_run_error_from_twenty_waves() {
    // R2 (a): the stored 20-wave plain deck at 10 MHz (tests/bank_balance.rs)
    // holds the same cycles 1 … 6 far from its end; no new run
    let p = pick(0);
    let seven = p.decks(1)[0].clone();
    let twenty = ph::measure(&p.plain, COSIM.as_ref(), &p.blocks, &[Pattern::Random], 20)
        .unwrap()
        .remove(0);
    let first: Vec<Vec<CoCycle>> = twenty.cycles.iter().map(|r| r[..6].to_vec()).collect();
    let d = &p.plain.design;
    let (a, b) = (eta(d, &seven.cycles), eta(d, &first));
    eprintln!("  10 MHz plain η, cycles 1–6: 7-wave run {a:?}; 20-wave run {b:?}");
    // R2 (a): the run-to-run error is 0, bit for bit
    assert_eq!(a, b);
    assert_eq!(twenty.cycles[0].len(), 20);
    let pc: Vec<String> = per_cycle(d, &twenty)
        .iter()
        .map(|v| format!("{v:.6}"))
        .collect();
    eprintln!("    20-wave run per cycle (Each, low): {pc:?}");
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_block_on_a_steady_window_ten_mhz() {
    // R4: #514's 1 MHz block pair at 10 MHz: one wave more, the same cycles
    let plain = ctx(0);
    let (bank, trap) = (plain.timing, plain.timing.with_shape(Shape::Trapezoid));
    let t0 = std::time::Instant::now();
    let base = plain
        .blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
        .unwrap();
    let mut steady = ctx(0);
    steady.after_waves = 1;
    let s = steady
        .blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
        .unwrap();
    eprintln!("    4 blocks: {:.0} s", t0.elapsed().as_secs_f64());
    let d = rl::block_energy(&base[0]).0;
    assert!(
        (rl::block_energy(block_of(
            &plain.blocks(COSIM.as_ref()).unwrap(),
            Pattern::Random
        ))
        .1 - rl::block_energy(&base[0]).1)
            .abs()
            < 1e-24
    );
    eprintln!(
        "### 10 MHz block, Random, ramp/40: the code's window → the steady window (points of D)"
    );
    for (k, name) in ["bank", "trapezoid"].iter().enumerate() {
        let (a, b) = (rl::block_energy(&base[k]), rl::block_energy(&s[k]));
        eprintln!(
            "  | {name} | kept {:.4} → {:.4} ({:+.6}) | delivered {:.4} → {:.4} | logic {} / {} |",
            100.0 * a.1 / d,
            100.0 * b.1 / d,
            100.0 * (b.1 - a.1) / d,
            100.0 * a.0 / d,
            100.0 * b.0 / d,
            base[k].outcome.functional(),
            s[k].outcome.functional()
        );
        assert!(s[k].outcome.functional() && base[k].outcome.functional());
        // R4: the same as at 1 MHz when the kept energy moves by at most
        // 0.0001 points of D
        assert!((b.1 - a.1).abs() / d <= 1e-6, "{name}: kept moves");
        let pin = cs::BLOCK_10[k];
        assert!((100.0 * a.1 / d - pin[0]).abs() < 5e-5 && (100.0 * b.1 / d - pin[1]).abs() < 5e-5);
        // conservation: the 8 rails' kept energy (their meters, cycles
        // 1 ..= 16) is the clocks' net (the sources' own account) over the
        // same cycles
        for b in [&base[k], &s[k]] {
            let by = &b.outcome.by_cycle[..BLOCK_WAVES];
            let c = by.iter().map(|x| x.clocks).sum::<f64>() / BLOCK_WAVES as f64;
            let r = (rl::block_energy(b).1 - c).abs() / d;
            eprintln!("    {name}: |kept − clocks' net| = {r:.2e} of D");
            assert!(r < 1e-6, "{name}: {r:e}");
        }
    }
}
