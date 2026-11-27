//! The slow loop on the real 8-phase block in ngspice (issues #716 and
//! #720; Criterion 3 part 1 of #586 / #295 → #23; src/bank_slow_block.rs,
//! src/bank_slow_block_seg.rs) at the 10 MHz #290 pick (`SRAM 0.70 V`, TT
//! 25 °C, the median #17 wire, `ramp/40`, the random pattern), all eight
//! rails banked with the real prefix-slice cells, each rail's slow loop at
//! `M = 32` with the pick's guarded hold, 16-cycle segments joined by `.ic`
//! restarts. Each segment is stored as it ends; a replay reports each
//! segment's cost as it was run. The stores are under
//! `$RECANT_SLOW_BLOCK_STORE` when it is set (else `CARGO_TARGET_TMPDIR`):
//! the bench and the block runs in `bank-cosim`, the segments in
//! `bank-slow-block` and `bank-slow-block-trapped`. Run with
//! `cargo test --release -p recant-spice --test spice bank_slow_block::the -- --ignored --nocapture`.
//!
//! **The plain 64-cycle pilot** (#716, ngspice 45.2 + KLU, 2026-11-22):
//! 416–461 s per 16-cycle segment (26.0–28.8 s per cycle), peak 1,169 MiB
//! per segment, 148,620 points. The `.ic` restarts apply every node to
//! 1.6e-12 V and passive restart boundaries stay continuous across every
//! `(phase, harmonic)` (`seam`: 0.96× amp / 0.97× deg at cycle 16, 1.02× /
//! 1.25× at cycle 48, vs 21.39× / 4.85× at the active update boundary at
//! cycle 32). Under #18's margins: 11 exits in all (10 on φ1–φ6, 1 on φ0, 0
//! on φ7) and 346 of 512 phase-cycles out (162 in cycles 0–31, 184 in
//! cycles 32–63). **Diagnosis:** that pilot ran the plain design
//! ([`recant_spice::bank_cosim_run::design`]) with no even-harmonic traps
//! (whereas `with_traps` adds traps and re-trims the odd resonators). Even
//! content held φ1, φ2, φ4 and φ5 above `WAVE_MARGIN` (1.1 %) from cycle 0
//! (plain k = 2 mean 2.8–8.7 mV on φ1–φ5, 0.20–9.39 mV across all rails
//! and cycles); on φ3 the even content (0.815 % of `Vdd` at cycle 0, k = 2
//! varying 2.20–3.63 mV) and odd error together held `band` ≥ 1.32 % on
//! 64/64 cycles (`band` ≥ 1.32–2.07 % across φ1–φ5). The odd-only slow
//! loop cannot cancel even content; on top of it the odd harmonics drifted
//! from the start (worst |amp| 0.0767 → 0.0811 on φ3, worst |phase|
//! 4.17° → 6.81° on φ5, the ~943-cycle first-harmonic envelope), and the
//! cycle-32 acquiring step kicked φ0's near-zero 9th to 0.0247 (its 1
//! exit). With one active update per phase (acquisition takes ~29; the
//! guarded hold's `window: 16` updates need ≥ 512 cycles, so `held` stays
//! `None`), the pilot validates the harness, the restarts and the cost,
//! not the lock. The loops charge 16 updates at 49.5–115.0 fJ per phase
//! per cycle [I]: η 0.97614/0.98784 with #18's controller, 0.97738/0.98908
//! (low) to 0.97404/0.98574 (high) with the loops.
//!
//! **The trapped 96-cycle check** (#720): the same run on
//! `bank_even::with_traps(&design, 100 fF)` (#383's knob: one undriven BVD
//! trap at 2ω, 4ω and 6ω on each rail, the odd resonators trimmed again),
//! each trapped rail starting at the rail model's even steady state, the
//! same start drive (no trim of its own), six segments and three updates
//! per phase (seed `0x720`).
//!
//! **Measured** (ngspice 45.2 + KLU, 2026-11-22; a replay reads all six
//! segments from the store in 1.1 s): 400–1,104 s per 16-cycle segment
//! (25.0–69.0 s per cycle at near-equal points; the spread is not
//! explained here, and the fastest 25.0–25.1 s/cycle slightly beat the
//! plain pilot's 26.0–28.8 s/cycle), peak 1,414 MiB per segment (+245 MiB
//! on the plain deck: 24 traps), 148,636–148,698 points. The `.ic`
//! restarts apply every node to 1.8e-12 V. Passive boundary ratios stay
//! near 1× against the active updates (`seam`: 0.94× [0.0000/0.0000] amp /
//! 0.98× [1.725°/1.755°] deg at cycle 16; 0.97× [0.0228/0.0236] / 1.12×
//! [0.152°/0.136°] at 48, where random-data 9th-harmonic jitter sets a
//! 2.36-point reference step; 1.13× [0.0029/0.0026] / 0.97× [0.003°/0.003°]
//! at 80; vs active updates 12.05× [0.0074/0.0006] / 13.97× [0.402°/0.029°]
//! at 32 and 10.46× [0.0106/0.0010] / 11.53× [0.497°/0.043°] at 64).
//! - **Even content.** The traps hold k = 2 to mean 0.03–1.28 mV across
//!   all eight rails (per-cycle max 1.72 mV, vs plain k = 2 mean 2.8–8.7 mV
//!   on φ1–φ5 and all-rail range 0.20–9.39 mV); k = 4 ≤ 0.89 mV and
//!   k = 6 ≤ 0.44 mV. Every rail starts inside `WAVE_MARGIN`: `band` at
//!   cycle 0 is 0.009–0.556 %.
//! - **Open-loop window 1 (cycles 0–31, before any update).** `band` stays
//!   ≤ 1.1 % on 7/8 rails (φ2/φ3/φ5 max 0.998 / 1.024 / 0.877 %; φ1 touches
//!   1.110 % once), with only 13 of 256 phase-cycles out under #18's
//!   margins and 1 of 256 under the pick's derived margins. Real open-loop
//!   odd-harmonic drift occurs on φ1–φ5 (e.g. φ5 9th −0.26 % → −2.23 %,
//!   φ1 9th +0.28 % → +1.84 %, φ3 5th −0.45 % → +1.67 %, φ2 9th
//!   +0.47 % → +1.42 %, φ4 7th −0.36 % → +1.05 %), while φ0, φ6 and φ7 stay
//!   near zero (cycle 31: φ0 9th −0.08 %, φ6 9th −0.18 %, φ7 7th +0.05 %).
//! - **Acquiring-step kicks and post-update ramps (cycles 32–95).** On the
//!   quiet rails φ0, φ6 and φ7, the growth after cycle 31 (φ0 9th
//!   −2.52 % → −5.80 %, φ6 9th −1.84 % → −3.97 %, φ7 7th −1.08 % → −2.40 %)
//!   is driven by the full acquiring sign-LMS steps at cycles 31 and 63
//!   kicking near-zero harmonics and ramping the resonators afterward (each
//!   10–14× seam measures only the first cycle of that ramp). The same
//!   acquiring kicks add onto φ1–φ5, where φ1 and φ2 9th turn back after
//!   cycle 63 (+4.33 % → +0.02 %, +4.83 % → +1.60 %) while φ3 5th (+5.46 %),
//!   φ4 7th (+4.92 %) and φ5 9th (−6.32 %, phase +0.45° → −4.71°) continue
//!   growing.
//! - **Band and margin exits occur mostly after cycle 32.** Over all 96
//!   cycles, φ0, φ4 and φ7 stay within `band` ≤ 1.1 % on 96/96 cycles (max
//!   0.292 / 1.047 / 0.441 %), φ6 on 95/96 (max 1.114 %), and φ1, φ2, φ3,
//!   φ5 on 44, 41, 51, 59 of 96 (max 2.925 / 2.209 / 2.419 / 1.836 %),
//!   leaving primarily after the cycle-31 and cycle-63 updates. Under #18's
//!   margins: 42 exits (12 / 27 / 3 in windows 1–3), 398 of 768
//!   phase-cycles out (13 / 152 / 233), per phase [1, 2, 1, 13, 10, 6, 7,
//!   2]. Under the pick's derived margins: 15 exits (1 / 8 / 6), 191 out
//!   (1 / 68 / 122), φ0, φ4 and φ7 never out. `held` stays `None` on every
//!   phase (two active updates, far from the guarded hold's window).
//! - **Energy.** 24 updates charged (16 active) at 49.5–115.0 fJ per phase
//!   per cycle [I]: η 0.97467/0.98628 with #18's controller (charged for
//!   8 resonators per rail, 3 of them undriven traps: 1.48e-3 of `C_T V²`
//!   per rail), 0.97738/0.98899 (low) to 0.97407/0.98568 (high) with the
//!   loops.
//!
//! So the traps remove the even-harmonic floor that held the plain pilot
//! out from cycle 0; in the 96-cycle trapped run, window 1 shows open-loop
//! odd drift on φ1–φ5 (with φ0, φ6 and φ7 flat and 7/8 rails inside
//! `band` ≤ 1.1 %), and windows 2–3 combine that unresolved drift with
//! full acquiring-mode sign-LMS kicks and post-step ramps on every phase.

use crate::bank_slow_block_symtree_g2_rule::{
    Integrity, is_judged_passive_seam, seg_len, seg_seam,
};
use recant_spice::asap7;
use recant_spice::bank::{C_REF, Design};
use recant_spice::bank_ballast::FinBallast;
use recant_spice::bank_cosim::{Pattern, errors};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_lock::{SUSTAINER, WAVE_MARGIN};
use recant_spice::bank_relock::Law;
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_block::{self as sb, Looped, Plant, exits, worst};
use recant_spice::bank_slow_cost::COST;
use recant_spice::ngspice_budget::{Ledger, check, recording};
use recant_spice::vdd_flavor::Cond;
use std::ops::Range;
use std::path::PathBuf;

/// The stores' root (module notes).
pub(crate) fn store() -> PathBuf {
    std::env::var_os("RECANT_SLOW_BLOCK_STORE")
        .filter(|s| !s.is_empty())
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from)
}

/// The loop of #426's pick (`tests/bank_relock_pick.rs`): `M = 32`, steps
/// of 0.05 of each margin, a proportional step of 1.5.
pub(crate) const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

/// The pick's law without the drift feed-forward (the block has no drift):
/// steps scaled to the derived margins, turned and sized by the envelope.
pub(crate) const LAW: Law = Law {
    scaled: true,
    ff: None,
    turn: true,
    env: true,
};

/// The traps' motional capacitance, F (#383's pick, as tests/bank_traps.rs).
pub(crate) const CM: f64 = 100e-15;

fn fj(x: f64) -> f64 {
    x * 1e15
}

/// The pick's run context and its random-pattern block runs (from the
/// bench store, recorded on `ledger`).
pub(crate) fn setup(ledger: &Ledger) -> (Ctx, Vec<recant_spice::bank_cosim_jobs::Block>) {
    let bench = store().join("bank-cosim");
    let cx = Ctx::new(&asap7::tools_dir(), &bench, 0).unwrap();
    assert_eq!((cx.design.pick.f, cx.design.pick.vdd), (10e6, 0.70));
    assert_eq!((cx.cond, cx.steps_per_ramp), (Cond::TYPICAL, None));
    let blocks = recording(ledger, || cx.blocks_for(&bench, &[Pattern::Random])).unwrap();
    (cx, blocks)
}

/// Failure text emitted by [`whole`] when the drive count does not match
/// `1 + cycles / LOOP.m` (filtered by parity mode's own update-count check).
pub(crate) const MISSING_UPDATE: &str = "an update is missing";

/// Print the segment table; the failures of its restarts (a jump over
/// [`Integrity::MAX_JUMP`], a judged passive boundary stepped more than
/// [`Integrity::MAX_SEAM`]× its flanking segments).
pub(crate) fn segments(d: &Design, r: &Looped) -> Vec<String> {
    segments_with(d, r, None)
}

/// [`segments`], excluding scheduled `FinBallast` onsets on sub-`SEGMENT`
/// (Law (b) 8-cycle) restarts when `fb` is provided.
pub(crate) fn segments_with(d: &Design, r: &Looped, fb: Option<&FinBallast>) -> Vec<String> {
    eprintln!(
        "| segment | wall s | s / cycle | peak MiB | points | read | .ic jump bank / block V | seam amp (Δ/ref) / deg (Δ/ref) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|");
    let mut fails = Vec::new();
    for (i, s) in r.segments.iter().enumerate() {
        let m = s.meta;
        let len = seg_len(r, i);
        let j = s.jump.map_or("—".into(), |j| {
            format!("{:.2e} / {:.2e}", j.bank, j.block)
        });
        let sm = seg_seam(d, r, i).map(|(_, x)| x);
        let txt = sm.map_or("—".into(), |x| {
            format!(
                "{:.2}x ({:.4}/{:.4}) / {:.2}x ({:.3}°/{:.3}°)",
                x.amp_ratio, x.amp.0, x.amp.1, x.deg_ratio, x.deg.0, x.deg.1
            )
        });
        eprintln!(
            "| {}–{} | {:.1} | {:.2} | {:.1} | {} | {} | {j} | {txt} |",
            s.first,
            s.first + len.saturating_sub(1),
            m.wall,
            m.wall / len.max(1) as f64,
            m.peak as f64 / f64::from(1 << 20),
            m.points,
            s.cached
        );
        if s.jump
            .is_some_and(|j| j.bank > Integrity::MAX_JUMP || j.block > Integrity::MAX_JUMP)
        {
            fails.push(format!("the restart at {} jumped: {:?}", s.first, s.jump));
        }
        if is_judged_passive_seam(r, i, fb) {
            match sm {
                Some(x)
                    if x.amp_ratio <= Integrity::MAX_SEAM && x.deg_ratio <= Integrity::MAX_SEAM => {
                }
                x => fails.push(format!("passive restart at {} stepped: {x:?}", s.first)),
            }
        }
    }
    fails
}

/// The run is whole: every cycle of every phase, every update.
pub(crate) fn whole(r: &Looped, cycles: usize) -> Vec<String> {
    let mut fails = Vec::new();
    for (ph, c) in r.cycles.iter().enumerate() {
        if c.len() != cycles || c.iter().any(|y| !y.co.band.is_finite()) {
            fails.push(format!("φ{ph}: {} cycles", c.len()));
        }
    }
    if r.drives.iter().any(|x| x.len() != 1 + cycles / LOOP.m) {
        fails.push(MISSING_UPDATE.into());
    }
    fails
}

/// Print the margin exits over `windows` and the whole run.
pub(crate) fn margin_exits(d: &Design, r: &Looped, windows: &[Range<usize>], cycles: usize) {
    for derived in [false, true] {
        let e = |rg: Range<usize>| exits(d, &r.cycles, rg, derived);
        let per: Vec<String> = windows
            .iter()
            .map(|w| {
                let x = e(w.clone());
                format!(
                    "{}–{}: {} ({} out)",
                    w.start,
                    w.end - 1,
                    x.total(),
                    x.total_out()
                )
            })
            .collect();
        let all = e(0..cycles);
        eprintln!(
            "### margin exits ({}): {}; all {} ({} out); per phase {:?}, out {:?}",
            if derived {
                "the pick's derived margins"
            } else {
                "#18's margins"
            },
            per.join(", "),
            all.total(),
            all.total_out(),
            all.exits,
            all.out
        );
    }
}

/// Print the loops' energy and η.
pub(crate) fn loop_energy(d: &Design, r: &Looped) {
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
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_holds_or_leaves_the_real_eight_phase_block() {
    const CYCLES: usize = 64;
    let ledger = Ledger::default();
    let (cx, blocks) = setup(&ledger);
    let d = &cx.design;
    let plant = Plant::new(&cx, &blocks, Pattern::Random).unwrap();
    let clock = std::time::Instant::now();
    let dir = store().join("bank-slow-block");
    let r = sb::run(&plant, (&LOOP, &LAW), (CYCLES, 0x716), &dir).unwrap();
    eprintln!(
        "### {}: 8 phases banked, the real block, {} cycles, M {}, guarded hold ({:.1} s here)",
        d.pick.name,
        CYCLES,
        LOOP.m,
        clock.elapsed().as_secs_f64()
    );
    let mut fails = segments(d, &r);
    let (pre, post) = (0..LOOP.m, LOOP.m..CYCLES);
    eprintln!("| phase | worst pre-update |amp| (k) / |phase| ° (k) / band | post-update | held |");
    eprintln!("|---|---|---|---|");
    for (ph, c) in r.cycles.iter().enumerate() {
        let w = |rg: Range<usize>| {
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
    margin_exits(d, &r, &[pre, post], CYCLES);
    loop_energy(d, &r);
    fails.extend(whole(&r, CYCLES));
    fails.extend(check(&ledger).1);
    fails.extend(recant_spice::ngspice::audit().1);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_with_traps_on_the_real_eight_phase_block() {
    const CYCLES: usize = 96;
    let ledger = Ledger::default();
    let (mut cx, blocks) = setup(&ledger);
    cx.design = be::with_traps(&cx.design, CM);
    let d = &cx.design;
    let plant = Plant::new(&cx, &blocks, Pattern::Random).unwrap();
    let clock = std::time::Instant::now();
    let dir = store().join("bank-slow-block-trapped");
    let r = sb::run(&plant, (&LOOP, &LAW), (CYCLES, 0x720), &dir).unwrap();
    eprintln!(
        "### {} with traps (C_m {:.0} fF at k = 2/4/6): 8 phases banked, the real block, {} cycles, M {}, guarded hold ({:.1} s here)",
        d.pick.name,
        CM * 1e15,
        CYCLES,
        LOOP.m,
        clock.elapsed().as_secs_f64()
    );
    let mut fails = segments(d, &r);
    let read = r.segments.iter().all(|s| s.cached);
    eprintln!("### all {} segments read = {read}", r.segments.len());
    // the even content and the in-band wave error per phase
    eprintln!(
        "| phase | k=2 start [model] mV | k=2 / 4 / 6 mV cycle 0 | mean | max | band % cycle 0 / min / max | cycles ≤ {:.1} % |",
        WAVE_MARGIN * 100.0
    );
    eprintln!("|---|---|---|---|---|---|---|");
    for (ph, c) in r.cycles.iter().enumerate() {
        let mv = |f: &dyn Fn(usize) -> f64| EVENS.map(|k| format!("{:.2}", f(k) * 1e3)).join(" / ");
        let at = |k: usize| c[0].co.v[k].abs();
        let mean = |k: usize| c.iter().map(|y| y.co.v[k].abs()).sum::<f64>() / c.len() as f64;
        let max = |k: usize| c.iter().map(|y| y.co.v[k].abs()).fold(0.0, f64::max);
        let band = c.iter().map(|y| y.co.band);
        let (lo, hi) = band
            .clone()
            .fold((f64::MAX, 0.0f64), |a, b| (a.0.min(b), a.1.max(b)));
        let start = plant.rails[ph].even.map_or(f64::NAN, |e| e[0].abs() * 1e3);
        eprintln!(
            "| φ{ph} | {start:.2} | {} | {} | {} | {:.3} / {:.3} / {:.3} | {} |",
            mv(&at),
            mv(&mean),
            mv(&max),
            c[0].co.band * 100.0,
            lo * 100.0,
            hi * 100.0,
            band.filter(|b| *b <= WAVE_MARGIN).count()
        );
    }
    // the odd errors per window, and the worst odd harmonic's trajectory
    let windows: Vec<Range<usize>> = (0..CYCLES).step_by(LOOP.m).map(|a| a..a + LOOP.m).collect();
    let marks = [0, 31, 63, 95];
    eprintln!(
        "| phase | worst |amp| (k) / |phase| ° (k) / band %, per window {:?} | worst k: amp % / phase ° at cycles {marks:?} | held |",
        windows
    );
    eprintln!("|---|---|---|---|");
    for (ph, c) in r.cycles.iter().enumerate() {
        let w: Vec<String> = windows
            .iter()
            .map(|rg| {
                let x = worst(d, &c[rg.clone()]);
                format!(
                    "{:.4} ({}) / {:.3} ({}) / {:.3}",
                    x.amp.0,
                    x.amp.1,
                    x.deg.0,
                    x.deg.1,
                    x.band * 100.0
                )
            })
            .collect();
        let k = worst(d, c).amp.1;
        let q = d.bank.harmonics().position(|h| h == k).unwrap_or(0);
        let traj: Vec<String> = marks
            .iter()
            .map(|&n| {
                let e = errors(d, &c[n].co.v)[q];
                format!("{:+.3} / {:+.2}", e.1 * 100.0, e.2)
            })
            .collect();
        eprintln!(
            "| φ{ph} | {} | k={k}: {} | {:?} |",
            w.join(" · "),
            traj.join(" → "),
            r.held[ph]
        );
    }
    margin_exits(d, &r, &windows, CYCLES);
    loop_energy(d, &r);
    // the open η charges #18's controller per resonator: 8 per rail where 5
    // are driven (the loops' η replaces it whole)
    let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
    let extra = SUSTAINER.controller_per_cycle(d.res.len())
        - SUSTAINER.controller_per_cycle(d.bank.harmonics().count());
    eprintln!(
        "### the open η's charge for 3 undriven traps' controllers per rail: {:.2e} of C_T V² (the loops' η holds none)",
        extra / ct_v2
    );
    fails.extend(whole(&r, CYCLES));
    let passive: Vec<usize> = r
        .segments
        .iter()
        .map(|s| s.first)
        .filter(|f| *f > 0 && !f.is_multiple_of(LOOP.m))
        .collect();
    if passive != [16, 48, 80] {
        fails.push(format!("passive restarts at {passive:?}"));
    }
    if plant.rails.iter().any(|x| x.even.is_none()) {
        fails.push("a trapped rail starts without its even state".into());
    }
    fails.extend(check(&ledger).1);
    fails.extend(recant_spice::ngspice::audit().1);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
