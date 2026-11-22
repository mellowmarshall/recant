//! The slow loop on the real 8-phase block in ngspice (issue #716; Criterion
//! 3 part 1 of #586 / #295 → #23; src/bank_slow_block.rs,
//! src/bank_slow_block_seg.rs): the 64-cycle pilot at the 10 MHz #290 pick
//! (`SRAM 0.70 V`, TT 25 °C, the median #17 wire, `ramp/40`, the random
//! pattern), all eight rails banked with the real prefix-slice cells, each
//! rail's slow loop at `M = 32` with the pick's guarded hold: four 16-cycle
//! segments joined by `.ic` restarts, one update per phase in the run
//! (after cycle 31) and the next one's drive after cycle 63. Run with
//! `cargo test --release -p recant-spice --test spice bank_slow_block::the -- --ignored --nocapture`.
//! Each segment is stored as it ends ([`STORE`]); a replay reports each
//! segment's cost as it was run.
//!
//! **Measured** (ngspice 45.2 + KLU, 2026-11-22): 416–461 s per 16-cycle
//! segment (26.0–28.8 s per cycle), peak 1,169 MiB per segment, 148,620
//! points. The `.ic` restarts apply every node to 1.6e-12 V and passive
//! restart boundaries stay continuous across every `(phase, harmonic)`
//! (`seam`: 0.96× amp / 0.97× deg at cycle 16, 1.02× / 1.25× at cycle 48,
//! vs 21.39× / 4.85× at the active update boundary at cycle 32). Across
//! cycles 0–63, open-loop start-up envelope drift (~943-cycle first-harmonic
//! envelope) produces 11 exits in all under #18's margins (10 on φ1–φ6, 1 on
//! φ0, 0 on φ7) and 346 of 512 phase-cycles out (162 in cycles 0–31, 184 in
//! cycles 32–63); φ1–φ5 leave in window 1 and stay out (worst |amp|
//! 0.0767 → 0.0811 on φ3, worst |phase| 4.17° → 6.81° on φ5), while the
//! cycle-32 full acquiring sign-LMS step kicks near-zero φ0's 9th harmonic
//! to 0.0247 (> 0.02, its 1 exit under #18's margins). Because 64 cycles
//! give only one active update per phase—far short of acquisition (~29
//! updates) or guarded hold (`window: 16` updates ≥ 512 cycles, so `held`
//! stays `None` on every phase)—this pilot validates the 8-phase harness,
//! restart continuity, and per-cycle cost, and does **not** yet decide
//! whether Criterion 3 lock holds. The loops charge 16 updates (8 active at
//! cycle 31 plus the 8 cycle-63 decisions) at 49.5–115.0 fJ per phase per
//! cycle [I]: η 0.97614/0.98784 with #18's controller, 0.97738/0.98908 (low)
//! to 0.97404/0.98574 (high) with the loops.

use recant_spice::asap7;
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_relock::Law;
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_block::{self as sb, Plant, exits, seam, worst};
use recant_spice::bank_slow_cost::COST;
use recant_spice::ngspice_budget::{Ledger, check, recording};
use recant_spice::vdd_flavor::Cond;

/// The bench's and the block runs' store (shared with tests/bank_cosim.rs).
const BENCH: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The segments' store.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-slow-block");

/// The loop of #426's pick (`tests/bank_relock_pick.rs`): `M = 32`, steps
/// of 0.05 of each margin, a proportional step of 1.5.
const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

/// The pick's law without the drift feed-forward (the block has no drift):
/// steps scaled to the derived margins, turned and sized by the envelope.
const LAW: Law = Law {
    scaled: true,
    ff: None,
    turn: true,
    env: true,
};

/// The pilot's cycles.
const CYCLES: usize = 64;

fn fj(x: f64) -> f64 {
    x * 1e15
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_holds_or_leaves_the_real_eight_phase_block() {
    let cx = Ctx::new(&asap7::tools_dir(), BENCH.as_ref(), 0).unwrap();
    let d = &cx.design;
    assert_eq!((d.pick.f, d.pick.vdd), (10e6, 0.70));
    assert_eq!((cx.cond, cx.steps_per_ramp), (Cond::TYPICAL, None));
    let ledger = Ledger::default();
    let blocks = recording(&ledger, || {
        cx.blocks_for(BENCH.as_ref(), &[Pattern::Random])
    })
    .unwrap();
    let plant = Plant::new(&cx, &blocks, Pattern::Random).unwrap();
    let seed = 0x716;
    let clock = std::time::Instant::now();
    let r = sb::run(&plant, (&LOOP, &LAW), (CYCLES, seed), STORE.as_ref()).unwrap();
    eprintln!(
        "### {}: 8 phases banked, the real block, {} cycles, M {}, guarded hold ({:.1} s here)",
        d.pick.name,
        CYCLES,
        LOOP.m,
        clock.elapsed().as_secs_f64()
    );
    eprintln!(
        "| segment | wall s | s / cycle | peak MiB | points | read | .ic jump bank / block V | seam amp (Δ/ref) / deg (Δ/ref) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|");
    for s in &r.segments {
        let m = s.meta;
        let j = s.jump.map_or("—".into(), |j| {
            format!("{:.2e} / {:.2e}", j.bank, j.block)
        });
        let sm = seam(d, &r.cycles, s.first).map_or("—".into(), |x| {
            format!(
                "{:.2}x ({:.4}/{:.4}) / {:.2}x ({:.3}°/{:.3}°)",
                x.amp_ratio, x.amp.0, x.amp.1, x.deg_ratio, x.deg.0, x.deg.1
            )
        });
        eprintln!(
            "| {}–{} | {:.1} | {:.2} | {:.1} | {} | {} | {j} | {sm} |",
            s.first,
            s.first + 15,
            m.wall,
            m.wall / 16.0,
            m.peak as f64 / f64::from(1 << 20),
            m.points,
            s.cached
        );
    }
    let (pre, post) = (0..LOOP.m, LOOP.m..CYCLES);
    eprintln!("| phase | worst pre-update |amp| (k) / |phase| ° (k) / band | post-update | held |");
    eprintln!("|---|---|---|---|");
    for (ph, c) in r.cycles.iter().enumerate() {
        let w = |rg: std::ops::Range<usize>| {
            let x = worst(d, &c[rg]);
            format!(
                "{:.4} ({}) / {:.3} ({}) / {:.5}",
                x.amp.0, x.amp.1, x.deg.0, x.deg.1, x.band
            )
        };
        eprintln!(
            "| φ{ph} | {} | {} | {:?} |",
            w(pre.clone()),
            w(post.clone()),
            r.held[ph]
        );
    }
    for derived in [false, true] {
        let e = |rg| exits(d, &r.cycles, rg, derived);
        let (a, b, all) = (e(pre.clone()), e(post.clone()), e(0..CYCLES));
        eprintln!(
            "### margin exits ({}): pre-update {} ({} cycles out), post-update {} ({} out), all {} ({} out); per phase {:?}",
            if derived {
                "the pick's derived margins"
            } else {
                "#18's margins"
            },
            a.total(),
            a.total_out(),
            b.total(),
            b.total_out(),
            all.total(),
            all.total_out(),
            all.exits
        );
    }
    let updates: usize = r.drives.iter().map(|x| x.len() - 1).sum();
    let active = updates.saturating_sub(r.drives.len());
    let e = sb::energy(d, (&LOOP, &COST), &r.cycles, updates);
    eprintln!(
        "### loop energy [I]: {:.1}–{:.1} fJ per phase per cycle, {updates} updates charged ({active} active in run), {:.1}–{:.1} fJ over the run; η open (#18's controller) {:.5}/{:.5}, with the loops {:.5}/{:.5} (low) {:.5}/{:.5} (high)",
        fj(e.per_cycle.0),
        fj(e.per_cycle.1),
        fj(e.total.0),
        fj(e.total.1),
        e.open.eta[0],
        e.open.eta[1],
        e.eta[0][0],
        e.eta[0][1],
        e.eta[1][0],
        e.eta[1][1]
    );
    // the run is whole, every restart holds its bank state, every ngspice
    // run stayed within its estimate
    let mut fails = Vec::new();
    for (ph, c) in r.cycles.iter().enumerate() {
        if c.len() != CYCLES || c.iter().any(|y| !y.co.band.is_finite()) {
            fails.push(format!("φ{ph}: {} cycles", c.len()));
        }
    }
    if r.drives.iter().any(|x| x.len() != 1 + CYCLES / LOOP.m) {
        fails.push("an update is missing".into());
    }
    if r.segments
        .iter()
        .filter_map(|s| s.jump)
        .any(|j| j.bank > 1e-6)
    {
        fails.push("a restart lost its bank state".into());
    }
    for s in &r.segments {
        if s.first > 0 && !s.first.is_multiple_of(LOOP.m) {
            let x = seam(d, &r.cycles, s.first).expect("passive seam");
            if x.amp_ratio > 3.0 || x.deg_ratio > 3.0 {
                fails.push(format!("passive restart at {} stepped: {x:?}", s.first));
            }
        }
    }
    let (_, bad) = check(&ledger);
    fails.extend(bad);
    fails.extend(recant_spice::ngspice::audit().1);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
