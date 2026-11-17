//! Goal 1 block & balance tests of issue #524: 8-phase block `G` per harmonic error,
//! amplitude premise on steady blocks (`after_waves = 1`), and steady balance knobs.

use recant_spice::asap7;
use recant_spice::bank::C_REF;
use recant_spice::bank_anchor::{BALANCE_STEADY_COSTS, BLOCK_K3_G_REL, BLOCK_KEPT_PT};
use recant_spice::bank_card_key::model_text;
use recant_spice::bank_cosim::{self as bc, BlockCycle, Pattern, Split};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{Error, HARMONICS, RAMPS};
use recant_spice::bank_margins as ms;
use recant_spice::bank_one_mhz as om;
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_step::{Step, kept_card};
use recant_spice::bank_trap_cap::CONTACT_OHM_FIN;
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use recant_spice::bank_trap_g::{self as tg, GBase};
use recant_spice::bank_trap_rails as rl;
use recant_spice::clocks::{TICKS, Timing};
use recant_spice::steady_margins as sm;
use std::path::Path;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const MARGIN_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
const TRAP: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

fn etas(pick: usize) -> (GBase, Timing) {
    let plain = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    kept_card(&model_text(plain.bench.tools()).unwrap()).unwrap();
    let vdd = plain.design.pick.vdd;
    let sw = tco::measure_corner_switch(
        plain.bench.tools(),
        &plain.bench.setup.pair.nmos,
        CONTACT_OHM_FIN,
        vdd,
        25.0,
        Some(TRAP.as_ref()),
    )
    .unwrap()
    .sw;
    let e =
        TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, &CORNER_SAFE_BANK, false).unwrap();
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let mut tc = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    tc.design = e.trapped.clone();
    let rt = ph::measure(&tc, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let drivers = [Drivers::Each, Drivers::Shared];
    let untrapped = drivers.map(|x| ph::of_rails(&e.ctx.design, &rp[0].cycles, x).eta);
    let trapped_eta = drivers.map(|x| ph::of_rails(&e.trapped, &rt[0].cycles, x).eta);
    let (del0, kept0) = rl::block_energy(block_of(&blks, Pattern::Random));
    let base = [0, 1].map(|x| cost::loss_per_op(kept0, del0, untrapped[x]));
    let gb = GBase {
        base,
        eta: trapped_eta,
        kept0,
        del0,
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
    };
    (gb, plain.timing)
}

fn run_block_pick(pick: usize, label: &str, d3_deg: f64) {
    let (gb, base_t) = etas(pick);
    let mut cases: Vec<(String, Error, Timing)> = vec![("nominal".into(), Error::None, base_t)];
    for k in HARMONICS {
        for (lbl, err) in [
            (format!("k={k} +2 deg"), Error::Phase(k, 2.0)),
            (format!("k={k} -2 deg"), Error::Phase(k, -2.0)),
            (format!("k={k} +2 pct"), Error::Amp(k, 2.0)),
            (format!("k={k} -2 pct"), Error::Amp(k, -2.0)),
        ] {
            cases.push((lbl, err, base_t.with_shape(err.shape())));
        }
    }
    for (lbl, err) in [
        (format!("k=3 +{d3_deg} deg (D)"), Error::Phase(3, d3_deg)),
        ("k=3 +5 pct (D edge)".into(), Error::Amp(3, 5.0)),
        ("k=3 -5 pct".into(), Error::Amp(3, -5.0)),
    ] {
        cases.push((lbl, err, base_t.with_shape(err.shape())));
    }
    let mut cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    kept_card(&model_text(cx.bench.tools()).unwrap()).unwrap();
    cx.after_waves = 1;
    let timings: Vec<Timing> = cases.iter().map(|c| c.2).collect();
    let blocks = cx
        .blocks_at(COSIM.as_ref(), Pattern::Random, &timings)
        .unwrap();
    let (d0, k0) = rl::block_energy(&blocks[0]);
    assert!(
        (100.0 * k0 / d0 - BLOCK_KEPT_PT[pick]).abs() < 5e-4,
        "{label} kept0={:.4} vs {}",
        100.0 * k0 / d0,
        BLOCK_KEPT_PT[pick]
    );
    let gb_steady = GBase {
        base: [0, 1].map(|d| [0, 1].map(|s| k0 + (1.0 - gb.eta[d][s]) * d0)),
        kept0: k0,
        del0: d0,
        ..gb
    };
    eprintln!(
        "### {label} 8-phase block (Random, after_waves=1, D0={d0:.4e} J, kept0={:.4} pt):",
        100.0 * k0 / d0
    );
    eprintln!(
        "| case | ok | del/D0 | kept/D0 (pt) | Δkept (pt) | G_rel Each [lo,hi] | G_rel Shared [lo,hi] | G_abs Each [lo,hi] |"
    );
    for ((lbl, _, _), blk) in cases.iter().zip(&blocks) {
        let (del, kept) = rl::block_energy(blk);
        let grel = gb_steady.g(kept, del, 0.0);
        let gabs = gb.g(kept, del, 0.0);
        eprintln!(
            "| {lbl} | {} | {:.5} | {:.4} | {:+.4} | [{:.5}, {:.5}] | [{:.5}, {:.5}] | [{:.5}, {:.5}] |",
            blk.outcome.functional(),
            del / d0,
            100.0 * kept / d0,
            100.0 * (kept - k0) / d0,
            grel[0][0],
            grel[0][1],
            grel[1][0],
            grel[1][1],
            gabs[0][0],
            gabs[0][1],
        );
        if let Some(j) = ["k=3 +2 deg", "k=3 -2 deg", "k=3 +2 pct", "k=3 -2 pct"]
            .iter()
            .position(|x| x == lbl)
        {
            let mid = 0.5 * (grel[0][0] + grel[0][1]);
            assert!(
                (mid - BLOCK_K3_G_REL[pick][j]).abs() < 5e-4,
                "{label} {lbl} mid={mid:.4} vs {}",
                BLOCK_K3_G_REL[pick][j]
            );
        }
        if !lbl.contains("9 deg") {
            assert!(blk.outcome.functional(), "{label} {lbl} broke logic!");
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal1_block_ten_mhz() {
    run_block_pick(0, "10 MHz SRAM 0.70 V", 6.4);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal1_block_one_mhz() {
    run_block_pick(1, "1 MHz SRAM 0.60 V", 9.0);
}

fn mean_i(c: &[BlockCycle]) -> [recant_spice::bank::Cx; 3] {
    let n = c.len() as f64;
    EVENS.map(|k| {
        c.iter()
            .fold(recant_spice::bank::Cx::default(), |a, y| a + y.i[k])
            .scale(1.0 / n)
    })
}

fn balance_evens(cx: &Ctx, blk: &Block, shifts: &[usize]) -> [recant_spice::harmonic::Even; TICKS] {
    let rp = if shifts.len() <= 1 {
        blk.rails.clone()
    } else {
        be::rotated(&blk.rails, shifts)
    };
    let vdd = cx.design.pick.vdd;
    let reps = Split::new(
        &cx.design,
        bc::mean_current(&blk.rails[bc::PHASE])[1],
        cx.stage.tau,
    )
    .replicas;
    std::array::from_fn(|p| {
        let s = Split::sharing(&cx.design, bc::mean_current(&rp[p])[1], cx.stage.tau, reps);
        let y: Vec<_> = EVENS
            .iter()
            .map(|&k| be::rail_y(&cx.design, &s, cx.stage.tau, &[], k))
            .collect();
        let m = mean_i(&rp[p]);
        let v = [0, 1, 2].map(|n| be::voltage(y[n], reps, m[n]));
        be::even_of(v, vdd)
    })
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (balance knobs on steady block + tick/3200)"]
fn goal1_balance_knobs_both_picks() {
    let tools = asap7::tools_dir();
    let sram = recant_spice::bank_step::pick_bench(&tools, Path::new(COSIM)).unwrap();
    let fine = Step::trap(3200);
    for (pick, label, vdd, ramp) in [
        (0, "10 MHz SRAM 0.70 V", 0.70, RAMPS[0]),
        (1, "1 MHz SRAM 0.60 V", 0.60, RAMPS[1]),
    ] {
        let mut cx_p = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
        kept_card(&model_text(cx_p.bench.tools()).unwrap()).unwrap();
        cx_p.after_waves = 1;
        let bp = cx_p.blocks_for(COSIM.as_ref(), &[Pattern::Random]).unwrap();
        let mut cx_b = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap().balanced();
        cx_b.after_waves = 1;
        let bb = cx_b.blocks_for(COSIM.as_ref(), &[Pattern::Random]).unwrap();

        let sets: Vec<(&str, [recant_spice::harmonic::Even; TICKS])> = vec![
            ("none (plain)", balance_evens(&cx_p, &bp[0], &[0])),
            ("copies 0,4", balance_evens(&cx_p, &bp[0], &[0, 4])),
            (
                "copies 0,2,4,6",
                balance_evens(&cx_p, &bp[0], &[0, 2, 4, 6]),
            ),
            ("balanced", balance_evens(&cx_b, &bb[0], &[0])),
            (
                "balanced+copies 0,2,4,6",
                balance_evens(&cx_b, &bb[0], &[0, 2, 4, 6]),
            ),
        ];
        let mut jobs = vec![
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ];
        for (_, es) in &sets {
            for j in tg::bench_jobs(ramp, es) {
                if !jobs.contains(&j) {
                    jobs.push(j);
                }
            }
        }
        let res = sm::measure(&sram, (vdd, true), Path::new(MARGIN_STORE), &jobs, fine).unwrap();
        for (p, s) in &res {
            assert!(
                s.conserved(1e-6) && s.drift().unwrap() < 1e-4,
                "{:?}",
                p.error
            );
        }
        let pts = sm::points(&res);
        let two = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
        eprintln!(
            "### {label} balance knobs (steady block after_waves=1 -> cell_steady tick/3200; 2° cost = {:.4} pt):",
            100.0 * two
        );
        for (j, (name, es)) in sets.iter().enumerate() {
            let r = tg::rises(&pts, ramp, es).unwrap();
            let ws = tg::worst_budget(&r[0], two);
            let we = tg::worst_budget(&r[1], two);
            eprintln!(
                "  {name}: single worst φ{} {:+.4}× ({:+.4} pt); Evens worst φ{} {:+.4}× ({:+.4} pt)",
                ws.0,
                ws.1,
                100.0 * ws.1 * two,
                we.0,
                we.1,
                100.0 * we.1 * two
            );
            assert!(
                (we.1 - BALANCE_STEADY_COSTS[pick][j]).abs() < 5e-4,
                "{label} {name}: {:.4} vs {}",
                we.1,
                BALANCE_STEADY_COSTS[pick][j]
            );
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (8-phase block G at joint patterns)"]
fn goal1_block_joint_probe() {
    for (pick, label, own, rd) in [
        (0, "10 MHz SRAM 0.70 V", ms::SRAM_070, ms::READING_D[0]),
        (1, "1 MHz SRAM 0.60 V", ms::SRAM_060, ms::READING_D[1]),
    ] {
        let (gb, base_t) = etas(pick);
        let mut cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
        kept_card(&model_text(cx.bench.tools()).unwrap()).unwrap();
        cx.after_waves = 1;
        let cases = [
            ("nominal", Error::None),
            (
                "own 0.15 pat(3,9)",
                Error::Joint {
                    set: own.set,
                    phase: 0.15,
                    amp: 0.15,
                    pflip: 3,
                    aflip: 9,
                },
            ),
            (
                "own 0.15 pat(0,0)",
                Error::Joint {
                    set: own.set,
                    phase: 0.15,
                    amp: 0.15,
                    pflip: 0,
                    aflip: 0,
                },
            ),
            (
                "own 0.20 pat(3,9)",
                Error::Joint {
                    set: own.set,
                    phase: 0.20,
                    amp: 0.20,
                    pflip: 3,
                    aflip: 9,
                },
            ),
            (
                "D 0.15 pat(3,9)",
                Error::Joint {
                    set: rd.set,
                    phase: 0.15,
                    amp: 0.15,
                    pflip: 3,
                    aflip: 9,
                },
            ),
            (
                "D 0.15 pat(0,0)",
                Error::Joint {
                    set: rd.set,
                    phase: 0.15,
                    amp: 0.15,
                    pflip: 0,
                    aflip: 0,
                },
            ),
        ];
        let timings: Vec<Timing> = cases
            .iter()
            .map(|(_, e)| base_t.with_shape(e.shape()))
            .collect();
        let blocks = cx
            .blocks_at(COSIM.as_ref(), Pattern::Random, &timings)
            .unwrap();
        let (d0, k0) = rl::block_energy(&blocks[0]);
        let gb_steady = GBase {
            base: [0, 1].map(|d| [0, 1].map(|s| k0 + (1.0 - gb.eta[d][s]) * d0)),
            kept0: k0,
            del0: d0,
            ..gb
        };
        eprintln!("### {label} 8-phase block joint probe (Random, after_waves=1):");
        for ((lbl, _), blk) in cases.iter().zip(&blocks) {
            let (del, kept) = rl::block_energy(blk);
            let grel = gb_steady.g(kept, del, 0.0);
            eprintln!(
                "  {lbl}: ok={} del/D0={:.5} kept={:.4} pt (Δ{:+.4} pt) G_rel Each=[{:.5},{:.5}] Shared=[{:.5},{:.5}]",
                blk.outcome.functional(),
                del / d0,
                100.0 * kept / d0,
                100.0 * (kept - k0) / d0,
                grel[0][0],
                grel[0][1],
                grel[1][0],
                grel[1][1],
            );
            assert!(blk.outcome.functional(), "{label} {lbl} failed");
        }
    }
}
