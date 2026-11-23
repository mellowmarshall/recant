//! The slow loop on the trapped real 8-phase block with a FinFET-switched
//! ballast in ngspice (issue #724; src/bank_ballast.rs,
//! src/bank_ballast_deck.rs; the plain and trapped runs:
//! tests/spice/bank_slow_block.rs, whose pick, loop, law, traps and stores
//! this run shares): every rail's rest gives up the plan's swing to 8
//! complementary pairs of switched groups driven by the recorded gcd trace,
//! 128 BSIM-CMG SRAM NMOS switches in all, over 32 cycles (two 16-cycle
//! segments, one passive restart at cycle 16, seed `0x724`). The segments
//! are stored in `bank-slow-block-ballast`; the trapped run without the
//! ballast (#720's first two segments, the same decks) is read from
//! `bank-slow-block-trapped` as the reference. Run with
//! `cargo test --release -p recant-spice --test spice bank_slow_block_ballast::the -- --ignored --nocapture`.
//!
//! **The plan.** gcd at the low end, step 32 stages (33.16 fF), 8 bits:
//! swing 8.456 pF of each rail's 10.000 pF rest (1.544 pF left). Per
//! phase 11,684 fins in 16 switches, 23 fins for 32 stages to 2,931 for
//! 4,096 (`R` 297.1 → 2.3 Ω, `R_on` 295.7 → 2.3 Ω). The first 32 cycles'
//! data codes go 255 (memory), 171 (forward), 110 (control): 10 code
//! changes, 30 pair swaps per phase, 480 switch toggles on the 8 rails.
//!
//! **Measured** (ngspice 45.2, 2026-11-22; a replay reads both segments in
//! 0.3 s): 534.2 / 535.9 s per segment (33.4 / 33.5 s per cycle, vs #720's
//! 25.0–69.0), peak 1,927 MiB (+513 MiB on #720's trapped deck: the 384
//! kept ballast nodes and 24 meters), 148,699 points. The `.ic` restart at
//! cycle 16 applies the bank to 7.5e-13 V, the block to 6.7e-13 V and the
//! ballast's `blm`/`bls`/`blg` to 1.1e-16 V; the passive seam is 0.99×
//! (0.0118/0.0120) amp and 0.99× (1.750°/1.763°) phase.
//! - **The wave.** Switching produces no large transient discontinuity,
//!   only small bumps on quiet rails at code changes (e.g. φ0 `+0.088 %` at
//!   cycle 4 and `+0.085 %` at cycle 13 vs `~0.071 %` on quiet cycles; φ7
//!   `+0.140 %` at cycle 13). On quiet rails φ0 and φ7, `band` climbs
//!   smoothly at `~0.07 %` per cycle (φ0 0.12 % → 2.31 %, φ7 → 2.35 %);
//!   φ1–φ6 swing up to ±0.5 percentage points cycle-to-cycle around mean
//!   slopes of 0.025–0.087 %/cycle, reaching 1.14–3.05 % at cycle 31
//!   (worst 1.50–3.05 %; no ballast, the same cycles: 0.06–1.11 %); worst
//!   odd error 0.0122–0.0519 amp, 1.38–3.29° (no ballast 0.0011–0.0463,
//!   0.38–2.21°). **Hypothesis (no control run separating the two yet):**
//!   the start drive is #18's for the plain R–C rest and does not account
//!   for the switched groups' `R + R_on` loss or the off switches' drain
//!   and Miller capacitance (the loop's first update is at cycle 31).
//! - **The balance** closes with `Vbal` in the load: Σ residual / Σ
//!   delivered within ±6.3e-5 on φ0–φ6 and 4.8e-4 on φ7 (no ballast within
//!   1.2e-4), worst cycle 1.84e-3 (no ballast 5.32e-3).
//! - **The switched groups** take 2,229.6 fJ and return 2,213.8 fJ per
//!   phase-cycle: 15.8 fJ net, the ballast groups' share 1.79 fJ.
//! - **The gates.** With the ramped 5 ns PWL Norton drivers (`τ_g = 0.5 ns`,
//!   no falling-edge recovery; `.ic` zeros `egp`/`egn` on both segments),
//!   the drivers charge 2,706.8 fJ over the run (net 591.7 fJ: `R_g` loss
//!   and gate leakage; quiet cycles match across the restart: seg 0
//!   0.321–0.337 / 0.147–0.168 fJ, seg 1 0.311–0.337 / 0.154–0.161 fJ):
//!   1.000× `½ C_gg V²` of the 221,008 rising fins at the sizing's 50 aF
//!   (effective 50.0 aF/fin including rising-edge `R_g` loss, vs ~45 aF/fin
//!   intrinsic `C_gg`), and 0.111× #18's model (24,325 fJ: `½ c_gate V²`
//!   per toggled stage of its T-gate pairs, 0.322 fF per stage; a switch
//!   has 0.72 fin per stage). A hard-switched static CMOS driver from fixed
//!   `V_dd` draws `Q·V ≈ C_gg V² = 2× ½ C_gg V²` per rise.
//! - **η** (low loop energy): 0.97742/0.98903 with the ballast as load (no
//!   ballast 0.97747/0.98902); less ramped gates and ballast-group loss
//!   (6.25e-4 of `C_T V²`; data-switch `R_on` overhead stays inside the
//!   data-group load, about 3.5e-4 additional if charged separately),
//!   0.97679/0.98841; with the static-CMOS gate bound `2× ½ C_gg V²`
//!   (1.16e-3 of `C_T V²`), 0.97626/0.98787.

use crate::bank_slow_block::{CM, LAW, LOOP, loop_energy, segments, setup, store, whole};
use recant_spice::bank::{C_REF, Design};
use recant_spice::bank_ballast::{self as bb, FinBallast, Kind};
use recant_spice::bank_ballast_deck::BalCycle;
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_even as be;
use recant_spice::bank_slow_block::{self as sb, Looped, Plant, worst};
use recant_spice::bank_slow_cost::COST;
use recant_spice::ngspice_budget::{Ledger, check};

const CYCLES: usize = 32;

pub(crate) fn fj(x: f64) -> f64 {
    x * 1e15
}

/// Per phase: the worst odd error and band over the run, and the largest
/// and the summed balance residual over delivered energy.
pub(crate) fn harmonics(d: &Design, r: &Looped) -> Vec<(sb::Worst, f64, f64)> {
    r.cycles
        .iter()
        .map(|c| {
            let w = worst(d, c);
            let worst_res = c
                .iter()
                .map(|y| y.co.residual().abs() / y.co.delivered)
                .fold(0.0, f64::max);
            let del: f64 = c.iter().map(|y| y.co.delivered).sum();
            let res: f64 = c.iter().map(|y| y.co.residual()).sum();
            (w, worst_res, res / del)
        })
        .collect()
}

/// The gate energy #18's model charges phase `ph` over the run's windows:
/// the toggles into cycles `1 … 31` (phases 0 and 1 swap a cycle early,
/// in the window before: `1 … 32`).
fn model_gate(fb: &FinBallast, ph: usize) -> f64 {
    fb.model_enable[1..=last(ph)].iter().sum()
}

/// The last cycle phase `ph` swaps into within the run's windows.
fn last(ph: usize) -> usize {
    if ph < 2 { CYCLES } else { CYCLES - 1 }
}

/// The fins whose gates rise on phase `ph` over the run's windows (one
/// group of each swapped pair).
fn rising_fins(fb: &FinBallast, ph: usize) -> f64 {
    (1..=last(ph) as i64)
        .flat_map(|c| {
            let x = fb.code(c - 1) ^ fb.code(c);
            fb.groups.iter().filter(move |g| x >> g.bit & 1 == 1)
        })
        .map(|g| f64::from(g.nfin))
        .sum()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_with_traps_and_ballast_on_the_real_eight_phase_block() {
    let ledger = Ledger::default();
    let (mut cx, blocks) = setup(&ledger);
    cx.design = be::with_traps(&cx.design, CM);
    let d = &cx.design;
    let vdd = cx.timing.vdd;
    let mut plant = Plant::new(&cx, &blocks, Pattern::Random).unwrap();
    let nmos = cx.bench.setup.pair.nmos.clone();
    let fb = FinBallast::new(&bb::trace(), CYCLES, &cx.stage, (&nmos, vdd)).unwrap();
    plant.ballast = Some(fb.clone());
    let rest = plant
        .rails
        .iter()
        .map(|r| r.split.rest.c)
        .fold(f64::MAX, f64::min);
    eprintln!(
        "### the plan: gcd trace at the low end, step {} stages ({:.2} fF), {} bits, swing {:.3} pF of the smallest rest {:.3} pF (left {:.3} pF); {} switches ({}), {} fins per phase, groups (stages / fins / R Ω / R_on Ω): {}",
        fb.step,
        fj(fb.lsb),
        fb.bits,
        fb.swing() * 1e12,
        rest * 1e12,
        (rest - fb.swing()) * 1e12,
        2 * fb.bits as usize * plant.rails.len(),
        nmos.model,
        fb.fins(),
        fb.groups
            .iter()
            .map(|g| format!("{}/{}/{:.1}/{:.1}", g.stages, g.nfin, g.r, g.r_on()))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let codes: Vec<String> = (0..=CYCLES as i64)
        .map(|c| fb.code(c).to_string())
        .collect();
    let pairs: u32 = (1..=CYCLES as i64).map(|c| fb.toggles(c)).sum();
    let changes = (1..=CYCLES as i64).filter(|&c| fb.toggles(c) > 0).count();
    eprintln!(
        "### switching: data codes {}; {changes} code changes, {pairs} pair swaps per phase over cycles 1–{CYCLES} ({} switch toggles on 8 rails)",
        codes.join(" "),
        2 * pairs * 8
    );
    let clock = std::time::Instant::now();
    let dir = store().join("bank-slow-block-ballast");
    let r = sb::run(&plant, (&LOOP, &LAW), (CYCLES, 0x724), &dir).unwrap();
    eprintln!(
        "### {} with traps and the switched ballast: {CYCLES} cycles, M {} ({:.1} s here)",
        d.pick.name,
        LOOP.m,
        clock.elapsed().as_secs_f64()
    );
    let mut fails = segments(d, &r);
    for s in &r.segments {
        if let Some(j) = s.jump {
            eprintln!(
                "### .ic jump at {}: ballast nodes {:.2e} V",
                s.first, j.ballast
            );
            if j.ballast > 1e-6 {
                fails.push(format!(
                    "the ballast's restart at {} jumped {:e}",
                    s.first, j.ballast
                ));
            }
        }
    }
    let read = r.segments.iter().all(|s| s.cached);
    eprintln!("### all {} segments read = {read}", r.segments.len());
    // the reference: the same trapped run without the ballast (#720's store)
    let mut bare = Plant::new(&cx, &blocks, Pattern::Random).unwrap();
    bare.ballast = None;
    let r0 = sb::run(
        &bare,
        (&LOOP, &LAW),
        (CYCLES, 0x720),
        &store().join("bank-slow-block-trapped"),
    )
    .unwrap();
    let read0 = r0.segments.iter().all(|s| s.cached);
    eprintln!(
        "### reference (no ballast): all {} segments read = {read0}",
        r0.segments.len()
    );
    let (h, h0) = (harmonics(d, &r), harmonics(d, &r0));
    eprintln!(
        "| phase | ballast worst |amp| (k) / |phase| ° (k) / band % | no ballast | balance: worst |res|/delivered, Σres/Σdel (ballast / none) |"
    );
    eprintln!("|---|---|---|---|");
    let f = |w: &sb::Worst| {
        format!(
            "{:.4} ({}) / {:.3} ({}) / {:.3}",
            w.amp.0,
            w.amp.1,
            w.deg.0,
            w.deg.1,
            w.band * 100.0
        )
    };
    for (ph, (a, b)) in h.iter().zip(&h0).enumerate() {
        eprintln!(
            "| φ{ph} | {} | {} | {:.2e}, {:+.2e} / {:.2e}, {:+.2e} |",
            f(&a.0),
            f(&b.0),
            a.1,
            a.2,
            b.1,
            b.2
        );
    }
    // the ballast's own meters
    let n = (r.ballast.len() * CYCLES) as f64;
    let sum = |g: &dyn Fn(&BalCycle) -> f64| -> f64 { r.ballast.iter().flatten().map(g).sum() };
    let (del, rec) = (sum(&|y| y.delivered), sum(&|y| y.recovered));
    let (gate, gate_net) = (sum(&|y| y.gate), sum(&|y| y.gate_net));
    let model: f64 = (0..r.ballast.len()).map(|ph| model_gate(&fb, ph)).sum();
    // the ballast groups' share of the switched branches' net loss
    let dummy: f64 = r
        .ballast
        .iter()
        .map(|c| {
            c.iter()
                .enumerate()
                .map(|(i, y)| {
                    (y.delivered - y.recovered) * fb.on_c(i as i64, Kind::Ballast) / fb.swing()
                })
                .sum::<f64>()
        })
        .sum();
    let toggled_stages: f64 = (0..r.ballast.len())
        .map(|ph| model_gate(&fb, ph) / (0.5 * cx.stage.c_gate * vdd * vdd))
        .sum();
    eprintln!(
        "### the switched groups: {:.2} fJ in / {:.2} fJ back / {:.3} fJ net per phase-cycle; the ballast groups' share of the net {:.3} fJ",
        fj(del / n),
        fj(rec / n),
        fj((del - rec) / n),
        fj(dummy / n)
    );
    let fins: f64 = (0..r.ballast.len()).map(|ph| rising_fins(&fb, ph)).sum();
    let est = 0.5 * bb::C_GG_FIN * vdd * vdd * fins;
    eprintln!(
        "### gate drives (ramped 5 ns PWL, τ_g = 0.5 ns, no fall recovery): {:.2} fJ charged ({:.3} fJ net: the drivers' loss and the gates' leakage) over the run; #18's ½ c_gate V² model {:.2} fJ ({:.0} ballast stages toggled, c_gate {:.3} fF per stage's T-gates), measured / model {:.4}; ½ C_gg V² of the {fins:.0} rising switch fins at the sizing's {:.0} aF/fin {:.2} fJ, measured / that {:.3} (effective {:.1} aF/fin including rising R_g loss; static CMOS driver ≈ C_gg V² = 2× ½ C_gg V²)",
        fj(gate),
        fj(gate_net),
        fj(model),
        toggled_stages,
        fj(cx.stage.c_gate),
        gate / model,
        bb::C_GG_FIN * 1e18,
        fj(est),
        gate / est,
        2.0 * gate / (vdd * vdd * fins) * 1e18
    );
    loop_energy(d, &r);
    let updates: usize = r.drives.iter().map(|x| x.len() - 1).sum();
    let e = sb::energy(d, (&LOOP, &COST), &r.cycles, updates);
    let e0 = sb::energy(d, (&LOOP, &COST), &r0.cycles, updates);
    let ct_v2 = (d.c0() + C_REF) * vdd * vdd;
    let extra = (gate + dummy) / n / ct_v2;
    let extra_cmos = (2.0 * est + dummy) / n / ct_v2;
    eprintln!(
        "### η with the loops (low loop energy): no ballast {:.5}/{:.5}; ballast {:.5}/{:.5}; less ramped gates + ballast-group loss ({:.2e} of C_T V², data-switch R_on kept in load): {:.5}/{:.5}; with static-CMOS gate bound 2×½C_ggV² ({:.2e}): {:.5}/{:.5}",
        e0.eta[0][0],
        e0.eta[0][1],
        e.eta[0][0],
        e.eta[0][1],
        extra,
        e.eta[0][0] - extra,
        e.eta[0][1] - extra,
        extra_cmos,
        e.eta[0][0] - extra_cmos,
        e.eta[0][1] - extra_cmos
    );
    // verify zero integrator restart offset: gate energy is non-negative on
    // every cycle and quiet-cycle gate energy matches across segments 0 and 1
    let (mut q0_lo, mut q0_hi, mut q1_lo, mut q1_hi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    let (mut qn0_lo, mut qn0_hi, mut qn1_lo, mut qn1_hi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (ph, cs) in r.ballast.iter().enumerate() {
        let mut s0 = Vec::new();
        let mut s1 = Vec::new();
        for (i, y) in cs.iter().enumerate() {
            if !(y.gate.is_finite() && y.gate >= 0.0) {
                fails.push(format!(
                    "φ{ph} cycle {i}: negative/non-finite gate {:e}",
                    y.gate
                ));
            }
            let swap_c = i as i64 + if ph < 2 { 1 } else { 0 };
            if fb.toggles(swap_c) == 0 {
                if i < 16 {
                    q0_lo = q0_lo.min(y.gate);
                    q0_hi = q0_hi.max(y.gate);
                    qn0_lo = qn0_lo.min(y.gate_net);
                    qn0_hi = qn0_hi.max(y.gate_net);
                    s0.push(y.gate);
                } else {
                    q1_lo = q1_lo.min(y.gate);
                    q1_hi = q1_hi.max(y.gate);
                    qn1_lo = qn1_lo.min(y.gate_net);
                    qn1_hi = qn1_hi.max(y.gate_net);
                    s1.push(y.gate);
                }
            }
        }
        let m0 = s0.iter().sum::<f64>() / s0.len() as f64;
        let m1 = s1.iter().sum::<f64>() / s1.len() as f64;
        if (m1 - m0).abs() > 1e-16 {
            fails.push(format!(
                "φ{ph}: quiet gate energy shifted across restart ({:.3} vs {:.3} fJ)",
                fj(m0),
                fj(m1)
            ));
        }
    }
    eprintln!(
        "### quiet cycles gate / net fJ: seg 0 [{:.3}..{:.3}] / [{:.3}..{:.3}]; seg 1 [{:.3}..{:.3}] / [{:.3}..{:.3}]",
        fj(q0_lo),
        fj(q0_hi),
        fj(qn0_lo),
        fj(qn0_hi),
        fj(q1_lo),
        fj(q1_hi),
        fj(qn1_lo),
        fj(qn1_hi)
    );
    fails.extend(whole(&r, CYCLES));
    let passive: Vec<usize> = r
        .segments
        .iter()
        .map(|s| s.first)
        .filter(|f| *f > 0)
        .collect();
    if passive != [16] {
        fails.push(format!("passive restarts at {passive:?}"));
    }
    if r.ballast.len() != 8 || r.ballast.iter().any(|c| c.len() != CYCLES) {
        fails.push("a ballast cycle is missing".into());
    }
    if !(gate.is_finite() && gate > 0.0 && del > rec) {
        fails.push(format!(
            "the meters: gate {gate:e}, in {del:e}, back {rec:e}"
        ));
    }
    fails.extend(check(&ledger).1);
    fails.extend(recant_spice::ngspice::audit().1);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
