//! Per-phase even-harmonic clocks on the cell bench and 8-phase block (issue
//! #478; `Shape::Evens`, `Error::Evens`): replays #465's 72 stored 8-rail
//! trap-deck runs (`no drift` and `−286 ppm` read `±25 %`, 3 source orders
//! each), drives #269's bench at every pipeline activation phase `a ∈ 0..8`
//! with its true `(φ_{a−1}, φ_a, φ_{a+1})` even-harmonic neighbourhood
//! (`10 MHz` and `1 MHz` ramps), and drives #370's 8-phase `px::chain` block
//! directly with each phase's own even vector on its own clock (`Shape::Evens`)
//! to measure `G` (#142) without #465's `φ2`-on-all-8 or `own_share` `[I]`
//! bounds.

use recant_spice::asap7;
use recant_spice::bank::{C_REF, Cx, Design};
use recant_spice::bank_cosim::{Pattern, Split, mean_current};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_rails::{self as rl, Steady};
use recant_spice::bank_trap_run::{self as tr, TrapCycle, Trapped};
use recant_spice::bank_trap_trim::{Trim, retuned};
use recant_spice::clocks::{Shape, TICKS, Timing};
use recant_spice::harmonic::Even;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
const STEADY: usize = 512;
const SEEDS: u64 = 3;
const DRIFT: f64 = -286.0;
const WORKERS: usize = 6;

const CASES: [(&str, f64, f64); 3] = [
    ("no drift", 0.0, READING_ERROR),
    ("-286 ppm, reading high", DRIFT, READING_ERROR),
    ("-286 ppm, reading low", DRIFT, -READING_ERROR),
];

fn read(err: f64) -> Option<Trim> {
    Some(Trim { err, rs: 0.0 })
}

fn model(d: &Design, s: &Split, tau: f64, mi: &[Cx]) -> [Cx; 3] {
    EVENS.map(|k| be::voltage(be::rail_y(d, s, tau, &[], k), s.replicas, mi[k]))
}

fn trap_loss(d: &Design, v: [Cx; 3]) -> f64 {
    let ts: Vec<_> = d.res.iter().filter(|r| r.k % 2 == 0).copied().collect();
    be::trap_cost(d, &ts, v).1
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn per_phase_even_vectors_on_the_bench_and_block() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let blocks = plain.blocks(COSIM.as_ref()).unwrap();
    let base_block = block_of(&blocks, Pattern::Random);
    let del_by_rail = rl::rail_delivered(base_block);
    let (del0, kept0) = rl::block_energy(base_block);
    let tau = plain.stage.tau;
    let vdd = plain.design.pick.vdd;
    let rails_t = ph::rails(&trapped.design, &blocks, Pattern::Random, tau).unwrap();
    let d = &trapped.design;
    let plant =
        |ppm: f64, t: Option<Trim>| t.map_or_else(|| d.shifted(ppm), |t| retuned(d, ppm, t));
    let reduced: Vec<Split> = rails_t.iter().map(|r| tr::reduced(&r.split)).collect();
    let sources: Vec<Vec<[Cx; 3]>> = rails_t
        .iter()
        .map(|r| {
            base_block.rails[r.ph]
                .iter()
                .map(|c| EVENS.map(|k| c.i[k].scale(r.split.replicas as f64)))
                .collect()
        })
        .collect();
    let mi: Vec<Vec<Cx>> = rails_t
        .iter()
        .map(|r| mean_current(&base_block.rails[r.ph]))
        .collect();

    // Replay all 72 stored 8-rail trap-deck runs from #465 (`0` ngspice runs).
    let mut st: Vec<Vec<Vec<Steady>>> = vec![vec![Vec::new(); CASES.len()]; TICKS];
    for p in 0..TICKS {
        for (c, &(_, ppm, err)) in CASES.iter().enumerate() {
            for seed in 0..SEEDS {
                let r = Trapped {
                    tools: trapped.bench.tools(),
                    temp: trapped.bench.setup.temp,
                    design: d,
                    timing: &trapped.timing,
                    ph: p,
                    split: &reduced[p],
                    source: &sources[p],
                    trim: read(err),
                };
                let seq = tr::order(sources[p].len(), CYCLES, 0x426 + seed);
                let cy: Vec<TrapCycle> = tr::run(&r, ppm, &seq, STORE.as_ref()).unwrap();
                assert_eq!(cy.len(), CYCLES);
                st[p][c].push(rl::steady(&cy, STEADY));
            }
        }
    }
    let (trap_replayed, _) = recant_spice::ngspice::audit();
    eprintln!("    replayed 72 trap-deck runs with {trap_replayed} ngspice calls");

    // Build 8-rail `[Even; TICKS]` sets: (case_idx, kind_name, seed_opt, [Even; TICKS]).
    let mut sets: Vec<(usize, &'static str, Option<u64>, [Even; TICKS])> = Vec::new();
    for (c, _) in CASES.iter().enumerate() {
        for (kind, pick_fn) in [
            ("mean", (|s: &Steady| s.mean) as fn(&Steady) -> [Cx; 3]),
            (
                "worst k=2 cycle",
                (|s: &Steady| s.worst) as fn(&Steady) -> [Cx; 3],
            ),
        ] {
            let env_es: [Even; TICKS] = std::array::from_fn(|p| {
                let v = rl::largest(&st[p][c].iter().map(pick_fn).collect::<Vec<_>>());
                be::even_of(v, vdd)
            });
            sets.push((c, kind, None, env_es));
            for seed in 0..SEEDS {
                let sd_es: [Even; TICKS] =
                    std::array::from_fn(|p| be::even_of(pick_fn(&st[p][c][seed as usize]), vdd));
                sets.push((c, kind, Some(seed), sd_es));
            }
        }
    }

    // Cell bench (#269): single-rail `Error::Even` and 8-phase `Error::Evens(rot_evens)`
    // at 10 MHz and 1 MHz ramps on the envelope sets, plus 10 MHz on per-seed sets.
    let mut bj: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        for &(_, _, seed_opt, es) in &sets {
            if seed_opt.is_none() || ramp == RAMPS[0] {
                for a in 0..TICKS {
                    bj.push((ramp, Some(Error::Even(es[a]))));
                    bj.push((ramp, Some(Error::Evens(rl::rot_evens(&es, a)))));
                }
            }
        }
    }
    bj.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    bj.dedup();
    let pts: Vec<bm::Point> = bj
        .chunks(WORKERS)
        .flat_map(|ch| bm::measure_jobs(&tools, MARGIN.as_ref(), ch).unwrap())
        .collect();
    let two = RAMPS.map(|ramp| bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap());

    // Direct 8-phase `px::chain` block runs with `Shape::Evens(d.bank, es)` on every set!
    let ev_timings: Vec<Timing> = sets
        .iter()
        .map(|&(_, _, _, es)| plain.timing.with_shape(Shape::Evens(d.bank, es)))
        .collect();
    let ev_blocks = plain
        .blocks_at(COSIM.as_ref(), Pattern::Random, &ev_timings)
        .unwrap();

    let mut fails = Vec::new();
    eprintln!(
        "| case | kind | scope | cell max phase (10 / 1 MHz ×2°) | cell own_share [I] (pt) | cell Evens del-share [I] (pt) | 8-phase block Δkept/D (pt) |"
    );
    eprintln!("|---|---|---|---|---|---|---|");
    for (idx, &(c, kind, seed_opt, es)) in sets.iter().enumerate() {
        let cname = CASES[c].0;
        let scope = seed_opt.map_or_else(|| "envelope".to_string(), |s| format!("seed {s}"));
        let r_single: [f64; TICKS] =
            std::array::from_fn(|a| bm::rise(&pts, RAMPS[0], Error::Even(es[a])).unwrap());
        let r_evens_10: [f64; TICKS] = std::array::from_fn(|a| {
            bm::rise(&pts, RAMPS[0], Error::Evens(rl::rot_evens(&es, a))).unwrap()
        });
        let max_10 = r_evens_10.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let max_1_str = if seed_opt.is_none() {
            let r_evens_1: [f64; TICKS] = std::array::from_fn(|a| {
                bm::rise(&pts, RAMPS[1], Error::Evens(rl::rot_evens(&es, a))).unwrap()
            });
            for a in 0..TICKS {
                if !rl::within(r_evens_10[a], two[0]) || !rl::within(r_evens_1[a], two[1]) {
                    fails.push(format!("{cname} {kind} phase {a}: over 0.34× budget"));
                }
            }
            let m1 = r_evens_1.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            format!("{:+.2}× / {:+.2}×", max_10 / two[0], m1 / two[1])
        } else {
            format!("{:+.2}× / —", max_10 / two[0])
        };
        let own_pt = 100.0 * rl::own_share(&r_single);
        let (del_net, del_clamped) = rl::delivered_share(&r_evens_10, &del_by_rail);
        let (del_ev, kept_ev) = rl::block_energy(&ev_blocks[idx]);
        let blk_rise = (kept_ev - kept0) / del0;
        let (del_net_pt, del_cl_pt, blk_pt) =
            (100.0 * del_net, 100.0 * del_clamped, 100.0 * blk_rise);
        if !ev_blocks[idx].outcome.functional() {
            fails.push(format!(
                "{cname} {kind} {scope}: 8-phase block logic check failed"
            ));
        }
        let _ = del_ev;
        eprintln!(
            "| {cname} | {kind} | {scope} | {max_10_1} | {own_pt:+.3} | {del_net_pt:+.3} (clamped {del_cl_pt:.3}) | {blk_pt:+.3} |",
            max_10_1 = max_1_str,
        );
    }

    // Compute #142 G (`Each` and `Shared`) side-by-side!
    let runs_p = ph::measure(&plain, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let runs_t = ph::measure(&trapped, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let all_loss = |ppm: f64, t: Option<Trim>| -> f64 {
        let p = plant(ppm, t);
        rails_t
            .iter()
            .map(|r| trap_loss(&p, model(&p, &r.split, tau, &mi[r.ph])))
            .sum()
    };
    let ct_v2 = TICKS as f64 * (d.c0() + C_REF) * vdd * vdd;
    let base_x = all_loss(0.0, None);

    eprintln!(
        "\n=== #142 G comparison (`φ2`-on-all-8 [I] vs `own_share` [I] vs per-phase `Evens` cell [I] vs direct 8-phase block `Shape::Evens`) ==="
    );
    for dr in [Drivers::Each, Drivers::Shared] {
        let ep = ph::of_rails(&plain.design, &runs_p[0].cycles, dr).eta;
        let et = ph::of_rails(d, &runs_t[0].cycles, dr).eta;
        let base = cost::loss_per_op(kept0, del0, ep);
        let g_rise = |r: f64, ppm: f64, err: f64| -> [f64; 2] {
            let x = all_loss(ppm, read(err)) - base_x;
            let l = cost::loss_per_op(kept0 + r.max(0.0) * del0, del0, et.map(|e| e - x / ct_v2));
            let a = [base[0] / l[0], base[1] / l[1]];
            [a[0].min(a[1]), a[0].max(a[1])]
        };
        let g_block = |b: &Block, ppm: f64, err: f64| -> [f64; 2] {
            let (del_b, kept_b) = rl::block_energy(b);
            let x = all_loss(ppm, read(err)) - base_x;
            let l = cost::loss_per_op(kept_b, del_b, et.map(|e| e - x / ct_v2));
            let a = [base[0] / l[0], base[1] / l[1]];
            [a[0].min(a[1]), a[0].max(a[1])]
        };
        eprintln!("--- {dr:?} ---");
        for (idx, &(c, kind, seed_opt, es)) in sets.iter().enumerate() {
            let (cname, ppm, err) = CASES[c];
            let scope = seed_opt.map_or_else(|| "envelope".to_string(), |s| format!("seed {s}"));
            let r_single: [f64; TICKS] =
                std::array::from_fn(|a| bm::rise(&pts, RAMPS[0], Error::Even(es[a])).unwrap());
            let r_evens: [f64; TICKS] = std::array::from_fn(|a| {
                bm::rise(&pts, RAMPS[0], Error::Evens(rl::rot_evens(&es, a))).unwrap()
            });
            let (_, wr) = rl::costliest(&r_single);
            let gw = g_rise(wr, ppm, err);
            let go = g_rise(rl::own_share(&r_single), ppm, err);
            let (_, del_cl) = rl::delivered_share(&r_evens, &del_by_rail);
            let ge = g_rise(del_cl, ppm, err);
            let gb = g_block(&ev_blocks[idx], ppm, err);
            if gb[0] < gw[0] - 1e-3 {
                fails.push(format!(
                    "{dr:?} {cname} {kind} {scope}: block G {gb:?} below φ2 bound {gw:?}"
                ));
            }
            let (gw0, gw1, go0, go1, ge0, ge1, gb0, gb1) =
                (gw[0], gw[1], go[0], go[1], ge[0], ge[1], gb[0], gb[1]);
            eprintln!(
                "    {cname} ({kind}, {scope}): φ2-all-8 [I] ×{gw0:.3}–{gw1:.3} | own_share [I] ×{go0:.3}–{go1:.3} | cell-Evens [I] ×{ge0:.3}–{ge1:.3} | 8-phase block Evens ×{gb0:.3}–{gb1:.3}"
            );
        }
    }

    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    total ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{joined}", joined = fails.join("\n"));
}
