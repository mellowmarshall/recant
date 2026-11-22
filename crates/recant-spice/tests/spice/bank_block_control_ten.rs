//! The positive control of `#142`'s block `G` at the `10 MHz` pick (issue
//! #506, item 3): #502's construction (`tests/bank_block_control.rs`) on
//! #494's `10 MHz` directional case (`tests/bank_trap_dir_g.rs`:
//! `DEFAULT_BANK`, `+286 ppm` read `+25 %`, `Code(169)`, `φ2` SPICE and 7
//! rails from the rail model, its `Δloss`).
//!
//! `S` is the worst-`k = 2` set, `u = S[φ2]` (the costliest rail on #494's
//! bench), `w` the rail of `S` that #494's bench prices lowest. The block
//! runs `u` on all 8 rails at `×1 .. ×16`, `w` on all 8 at `×8` and `×16`,
//! and `S` at `×8` and `×16`. Two benches price each set at the `10 MHz`
//! ramp: #494's (`LVT 0.70 V`) and the pick's own (`SRAM 0.70 V`, the
//! block's devices and card). [`bank_block_control`]'s rule (set before
//! #502's runs; this slice's run notes `08:37:19`, before these runs)
//! decides whether each bench predicts the block, and which bench `G` is a
//! lower bound of the block `G` on every measured set.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_block_control::{self as bc, Pair, SCALES, Verdict};
use recant_spice::bank_card_key::{KEPT, model_text};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even as be;
use recant_spice::bank_margin::{self as bm, Error, Point, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, DEFAULT_BANK, PREBIAS_PPM,
};
use recant_spice::bank_trap_cap_run::TrapCapCycle;
use recant_spice::bank_trap_corners::{self as tco, CapJobSpec, TrappedEnv};
use recant_spice::bank_trap_g::{self as tg, GBase, RailGs, rises_evens};
use recant_spice::bank_trap_rails as rl;
use recant_spice::bank_trap_run::{self as tr, Trapped};
use recant_spice::bank_trap_trim::Trim;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::lal2::Family;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_sweep::Bench;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
/// At most 2 ngspice runs at once (this host's memory rule).
const WORKERS: usize = 2;
const RAMP: f64 = RAMPS[0];
const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
const STEADY: usize = 512;
/// The scales of the resolution sets.
const TINY: [f64; 4] = [0.01, 0.02, 0.03, 0.05];
/// The bench `G` constructions: bench × kind × delivered term.
const KINDS: [&str; 8] = [
    "LVT costliest, del0",
    "LVT cell, del0",
    "LVT costliest, block del",
    "LVT cell, block del",
    "SRAM costliest, del0",
    "SRAM cell, del0",
    "SRAM costliest, block del",
    "SRAM cell, block del",
];

/// The runs `jobs` and the 3 references on bench `b`, 2 at a time.
fn bench(b: &Bench, on: (Flavor, f64), jobs: &[(f64, Option<Error>)]) -> Vec<Point> {
    let mut all = vec![
        (RAMP, None),
        (RAMP, Some(Error::None)),
        (RAMP, Some(Error::Phase(3, 2.0))),
    ];
    for j in jobs {
        if !all.contains(j) {
            all.push(*j);
        }
    }
    let t0 = std::time::Instant::now();
    let p: Vec<_> = all
        .chunks(WORKERS)
        .flat_map(|ch| bm::measure_on(b, on, MARGIN.as_ref(), ch).unwrap())
        .collect();
    eprintln!(
        "    bench {:?}: {} runs, {:.0} s",
        on.0,
        all.len(),
        t0.elapsed().as_secs_f64()
    );
    p
}

fn blocks(e: &TrappedEnv, sets: &[[Even; TICKS]]) -> Vec<Block> {
    let timings: Vec<_> = sets
        .iter()
        .map(|es| e.ctx.timing.with_shape(Shape::Evens(e.trapped.bank, *es)))
        .collect();
    timings
        .chunks(WORKERS)
        .flat_map(|t| {
            let t0 = std::time::Instant::now();
            let b = e.ctx.blocks_at(COSIM.as_ref(), Pattern::Random, t).unwrap();
            eprintln!(
                "    blocks {}: {:.0} s",
                t.len(),
                t0.elapsed().as_secs_f64()
            );
            b
        })
        .collect()
}

/// #494's `10 MHz` directional case: the environment, its 2 sets (mean,
/// worst `k = 2`) and its `Δloss`, J (`tests/bank_trap_dir_g.rs`).
fn directional(e: &TrappedEnv) -> ([[Even; TICKS]; 2], f64) {
    let (ppm, trim) = (
        286.0,
        tco::directional_trim(286.0, 0.25, BIAS_12_PCT, PREBIAS_PPM),
    );
    let specs: Vec<CapJobSpec> = (0..3)
        .map(|seed| CapJobSpec {
            env_idx: 0,
            tag: "10MHz dir +286+25%",
            ph: 2,
            ppm,
            trim,
            seed,
        })
        .collect();
    let done = tco::run_cap_jobs(
        std::slice::from_ref(e),
        &specs,
        CYCLES,
        0x478,
        WORKERS,
        STORE.as_ref(),
    )
    .unwrap();
    let code = tc::pick_code(&e.trapped, e.bank, &e.sw, ppm, trim);
    assert_eq!(code, tc::CapCode::Code(169));
    let (act, pl) = (
        CapAct::new(e.bank, &e.sw, code),
        tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm),
    );
    let sts: Vec<_> = done
        .iter()
        .map(|cy| {
            rl::steady(
                &cy.iter()
                    .map(TrapCapCycle::as_trap_cycle)
                    .collect::<Vec<_>>(),
                STEADY,
            )
        })
        .collect();
    let es = |worst: bool| {
        let mut v = e.model_evens(&pl, act);
        let x: Vec<[Cx; 3]> = sts
            .iter()
            .map(|s| if worst { s.worst } else { s.mean })
            .collect();
        v[2] = be::even_of(rl::largest(&x), e.trapped.pick.vdd);
        v
    };
    let phi2 = done
        .iter()
        .map(|cy| {
            let (m, s) = rl::steady_cap_loss(cy, STEADY);
            m + s
        })
        .sum::<f64>()
        / 3.0;
    let loss8: f64 = (0..TICKS)
        .map(|p| {
            if p == 2 {
                phi2
            } else {
                let (m, s) =
                    tc::trap_cap_loss(&e.trapped, &pl, act, e.model_phasors(&pl, act, p).0);
                m + s
            }
        })
        .sum();
    let base: f64 = (0..TICKS)
        .map(|p| {
            (0..3u64)
                .map(|seed| {
                    let r = Trapped {
                        tools: e.ctx.bench.tools(),
                        temp: e.ctx.bench.setup.temp,
                        design: &e.trapped,
                        timing: &e.ctx.timing,
                        ph: p,
                        split: &e.reduced[p],
                        source: &e.sources[p],
                        trim: Some(Trim {
                            err: READING_ERROR,
                            rs: 0.0,
                        }),
                    };
                    let seq = tr::order(e.sources[p].len(), CYCLES, 0x426 + seed);
                    rl::steady_trap_loss(&tr::run(&r, 0.0, &seq, STORE.as_ref()).unwrap(), STEADY)
                })
                .sum::<f64>()
                / 3.0
        })
        .sum();
    ([es(false), es(true)], loss8 - base)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_ten_mhz_block_moves_and_the_bench_bounds_are_checked_on_it() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let b = &plain.bench;
    let sw = tco::measure_corner_switch(
        b.tools(),
        &b.setup.pair.nmos,
        CONTACT_OHM_FIN,
        0.70,
        25.0,
        Some(STORE.as_ref()),
    )
    .unwrap()
    .sw;
    let e = TrappedEnv::build(&plain, COSIM.as_ref(), CM, sw, &DEFAULT_BANK, false).unwrap();
    let vdd = e.trapped.pick.vdd;
    let (real, extra) = directional(&e);
    let s = real[1];

    // the benches: #494's LVT 0.70 V and the pick's own SRAM 0.70 V
    let lvt_b = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let sram_b = &e.ctx.bench;
    assert_eq!(
        fingerprint(&model_text(sram_b.tools()).unwrap()),
        KEPT[0].1,
        "the SRAM bench's card is the block's"
    );
    // u: the costliest rail on #494's bench; w: the rail it prices lowest
    let lvt0 = bench(&lvt_b, (FLAVOR, VDD), &tg::bench_jobs(RAMP, &s));
    let single = tg::rises(&lvt0, RAMP, &s).unwrap()[0];
    let (ua, _) = rl::costliest(&single);
    let wa = (0..TICKS)
        .min_by(|&a, &c| single[a].total_cmp(&single[c]))
        .unwrap();
    assert_eq!(ua, 2, "u is φ2");
    let (u, w) = (s[ua], s[wa]);
    let mut ctl: Vec<(String, [Even; TICKS])> = SCALES
        .iter()
        .map(|&k| (format!("φ{ua} on all 8 ×{k}"), bc::uniform(u, k)))
        .collect();
    for k in [8.0, 16.0] {
        ctl.push((format!("φ{wa} on all 8 ×{k}"), bc::uniform(w, k)));
    }
    for k in [8.0, 16.0] {
        ctl.push((format!("S ×{k}"), bc::scaled(&s, k)));
    }
    let tiny: Vec<[Even; TICKS]> = [u, w]
        .iter()
        .flat_map(|&v| TINY.map(|k| bc::uniform(v, k)))
        .collect();
    let mv = |v: Even| {
        format!(
            "{:.3}/{:.3}/{:.3}",
            v.amp[0] * vdd * 1e3,
            v.amp[1] * vdd * 1e3,
            v.amp[2] * vdd * 1e3
        )
    };
    eprintln!(
        "  u = φ{ua}: k=2/4/6 {} mV; w = φ{wa}: {} mV; Δloss {:+.3} fJ",
        mv(u),
        mv(w),
        extra * 1e15
    );

    let evens_jobs = |es: &[Even; TICKS]| -> Vec<(f64, Option<Error>)> {
        (0..TICKS)
            .map(|a| (RAMP, Some(Error::Evens(rl::rot_evens(es, a)))))
            .collect()
    };
    let mut jobs: Vec<_> = tiny.iter().flat_map(evens_jobs).collect();
    for x in ctl.iter().map(|c| c.1).chain(real) {
        jobs.extend(tg::bench_jobs(RAMP, &x));
    }
    let lvt = bench(&lvt_b, (FLAVOR, VDD), &jobs);
    let sram = bench(sram_b, (Flavor::Sram, vdd), &jobs);

    // the blocks: #494's 2 sets (stored), the control and resolution sets
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let delivered = rl::rail_delivered(block_of(&blks, Pattern::Random));
    let real_b = blocks(&e, &real);
    let ctl_b = blocks(&e, &ctl.iter().map(|x| x.1).collect::<Vec<_>>());
    let tiny_b = blocks(&e, &[tiny[0], tiny[TINY.len()]]);
    let (kept0, del0) = (e.kept0, e.del0);

    let price = |pts: &[Point], x: &[Even; TICKS]| {
        bc::predicted(&rises_evens(pts, RAMP, x).unwrap(), &delivered)
    };
    let two = |pts: &[Point]| bm::rise(pts, RAMP, Error::Phase(3, 2.0)).unwrap();
    eprintln!(
        "\n  | control set | block Δkept/D (pt) | LVT 0.70 V price (pt) | SRAM 0.70 V price (pt) |"
    );
    eprintln!("  |---|---|---|---|");
    let (mut pl, mut ps, mut failed, mut ok) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for ((name, x), b) in ctl.iter().zip(&ctl_b) {
        if !b.outcome.functional() {
            eprintln!("  | {name} | the block fails its logic check | — | — |");
            failed.push(name.clone());
            continue;
        }
        let br = bc::block_rise(rl::block_energy(b).1, kept0, del0);
        let (lp, sp) = (price(&lvt, x), price(&sram, x));
        eprintln!(
            "  | {name} | {:+.3} | {:+.3} | {:+.3} |",
            100.0 * br,
            100.0 * lp,
            100.0 * sp
        );
        pl.push(Pair {
            block: br,
            price: lp,
        });
        ps.push(Pair {
            block: br,
            price: sp,
        });
        ok.push((name.clone(), *x, b));
    }
    let (vl, vs) = (Verdict::of(&pl), Verdict::of(&ps));
    let res =
        |pts: &[Point]| bc::resolution(&tiny.iter().map(|x| price(pts, x)).collect::<Vec<_>>());
    let res_b = bc::resolution(
        &tiny_b
            .iter()
            .chain(&real_b)
            .map(|b| bc::block_rise(rl::block_energy(b).1, kept0, del0))
            .collect::<Vec<_>>(),
    );
    let (res_l, res_s) = (res(&lvt), res(&sram));
    eprintln!(
        "  resolution (pt of D): block {:.4}, LVT bench {:.4}, SRAM bench {:.4}; 3rd's 2° cost: LVT {:.5}, SRAM {:.5}",
        100.0 * res_b,
        100.0 * res_l,
        100.0 * res_s,
        two(&lvt),
        two(&sram)
    );
    let ratio = |p: &[Pair]| {
        p.iter()
            .map(|x| x.price / x.block)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| {
                (a.0.min(x), a.1.max(x))
            })
    };
    let (ol, os) = (ratio(&pl), ratio(&ps));
    eprintln!(
        "  price over the block: LVT ×{:.2} .. ×{:.2}, SRAM ×{:.2} .. ×{:.2}",
        ol.0, ol.1, os.0, os.1
    );
    eprintln!(
        "  verdict: block moves {}; LVT predicts {} ({}/{} resolved agree); SRAM predicts {} ({}/{})",
        vl.moves,
        vl.predicts(),
        vl.agree,
        vl.resolved,
        vs.predicts(),
        vs.agree,
        vs.resolved
    );

    // G (#486's construction) and the bound check on every measured set
    let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let mut tc_ctx = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    tc_ctx.design = e.trapped.clone();
    let rt = ph::measure(&tc_ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let eta = |d, cy, dr| ph::of_rails(d, cy, dr).eta;
    let dr = [Drivers::Each, Drivers::Shared];
    let gb = GBase {
        base: dr.map(|d| cost::loss_per_op(kept0, del0, eta(&e.ctx.design, &rp[0].cycles, d))),
        eta: dr.map(|d| eta(&e.trapped, &rt[0].cycles, d)),
        kept0,
        del0,
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
    };
    let mut sets: Vec<(String, [Even; TICKS], &Block)> = ["mean", "worst-k2"]
        .iter()
        .zip(real)
        .zip(&real_b)
        .map(|((n, x), b)| (n.to_string(), x, b))
        .collect();
    sets.extend(ok.iter().map(|(n, x, b)| (n.clone(), *x, *b)));
    let mut holds = [true; 8];
    let mut whole = [[[f64::INFINITY, 0.0f64]; 2]; 9];
    eprintln!(
        "\n  | set | block G low (Each / Shared) | {} |",
        KINDS.join(" | ")
    );
    eprintln!("  |---|---|{}", "---|".repeat(8));
    for (i, (name, x, b)) in sets.iter().enumerate() {
        let (db, kb) = rl::block_energy(b);
        let gblk = gb.g(kb, db, extra);
        let mut g = Vec::new();
        for pts in [&lvt, &sram] {
            let [single, evens] = tg::rises(pts, RAMP, x).unwrap();
            let gs = RailGs::new(&gb, &single, &evens, &delivered, (db, kb), extra);
            let (cr, cell) = (
                rl::costliest(&single).1,
                rl::delivered_share(&evens, &delivered).1,
            );
            g.extend([
                gs.costliest.1,
                gs.cell,
                bc::of_rise_at(&gb, cr, db, extra),
                bc::of_rise_at(&gb, cell, db, extra),
            ]);
        }
        let row: Vec<String> = g
            .iter()
            .map(|k| format!("{:.3} / {:.3}", k[0][0], k[1][0]))
            .collect();
        eprintln!(
            "  | {name} | {:.3} / {:.3} | {} |",
            gblk[0][0],
            gblk[1][0],
            row.join(" | ")
        );
        for (k, gk) in g.iter().enumerate() {
            holds[k] &= bc::holds(*gk, gblk);
        }
        if i < real.len() {
            for (k, gk) in g.iter().chain([&gblk]).enumerate() {
                for d in 0..2 {
                    whole[k][d] = [whole[k][d][0].min(gk[d][0]), whole[k][d][1].max(gk[d][1])];
                }
            }
        }
    }
    let span = |g: [[f64; 2]; 2]| {
        format!(
            "×{:.3}–{:.3} / ×{:.3}–{:.3}",
            g[0][0], g[0][1], g[1][0], g[1][1]
        )
    };
    eprintln!("  on #494's 2 sets: block G {}", span(whole[8]));
    for k in 0..8 {
        eprintln!(
            "  {}: {} on #494's 2 sets; a lower bound on all {} measured sets: {}",
            KINDS[k],
            span(whole[k]),
            sets.len(),
            holds[k]
        );
    }
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}; failed control sets {failed:?}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let b: Vec<f64> = pl.iter().map(|p| p.block).collect();
    eprintln!("  block rises on the control sets with logic: {b:?}; holds {holds:?}");

    // the control's result (the rule of `bank_block_control`, written in
    // this slice's run notes before these runs): the block moves,
    // monotonically on φ2; the ×16 sets of w and S break its logic, as at
    // 1 MHz
    assert!(vs.moves && vl.moves);
    assert!(b[..SCALES.len()].windows(2).all(|x| x[1] > x[0]), "{b:?}");
    assert_eq!(failed, ["φ5 on all 8 ×16", "S ×16"]);
    // neither bench predicts the block
    assert_eq!((vl.predicts(), vl.agree, vl.resolved), (false, 0, 6));
    assert_eq!((vs.predicts(), vs.agree, vs.resolved), (false, 0, 5));
    // #494's LVT G kinds are lower bounds of the block G on every measured
    // set (loose); no SRAM bench G kind is
    assert_eq!(holds, [true, true, true, true, false, false, false, false]);
    // replay checks of the printed figures
    let pt = |x: f64, want: f64| assert!((100.0 * x - want).abs() < 5e-4, "{x} {want}");
    for (x, want) in b.iter().zip([0.012, 0.058, 0.147, 0.424, -0.040, 0.088]) {
        pt(*x, want);
    }
    for (x, want) in pl.iter().zip([0.225, 1.571, 4.797, 15.472, 3.832, 2.837]) {
        pt(x.price, want);
    }
    for (x, want) in ps
        .iter()
        .zip([-0.056, -0.266, -0.509, -0.604, 0.561, -0.028])
    {
        pt(x.price, want);
    }
    pt(res_b, 0.0040);
    pt(res_l, 0.0095);
    pt(res_s, 0.0025);
    let near = |g: [[f64; 2]; 2], w: [f64; 4]| {
        [g[0][0], g[0][1], g[1][0], g[1][1]]
            .iter()
            .zip(w)
            .all(|(a, b)| (a - b).abs() < 5e-4)
    };
    assert!(
        near(whole[8], [0.941, 0.961, 0.933, 0.938]),
        "block {:?}",
        whole[8]
    );
    assert!(
        near(whole[0], [0.872, 0.912, 0.857, 0.876]),
        "LVT costliest {:?}",
        whole[0]
    );
    assert!(
        near(whole[1], [0.901, 0.933, 0.889, 0.902]),
        "LVT cell {:?}",
        whole[1]
    );
}
