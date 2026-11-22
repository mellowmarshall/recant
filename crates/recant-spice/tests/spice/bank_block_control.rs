//! The positive control of `#142`'s block `G` (issue #502) at the `1 MHz`
//! pick (`PICKS[1]`, `SRAM 0.60 V`, `CORNER_SAFE_BANK`), from #494's
//! stored runs and new block and cell bench runs.
//!
//! The control vectors: `S`, the `+286 ppm` directional worst-`k = 2` SPICE
//! set (the largest of #494's 4 sets), `u = S[φ2]` (the costliest rail on
//! #494's bench) and `w = S[φ5]` (the rail #494's bench prices below the
//! plain bank). The block runs `u` on all 8 rails at `×1 .. ×16`, `w` on
//! all 8 rails at `×8` and `×16`, and `S` at `×8` and `×16`. Two benches
//! price each set at the `1 MHz` ramp: #494's bench (`LVT 0.70 V`,
//! `bank_margin`'s cell) and the same cell on the pick's own bench (the
//! block's `SRAM 0.60 V` devices and card). [`bank_block_control`]'s rule
//! decides whether each bench predicts the block, and which bench `G` is a
//! lower bound of the block `G` on every measured set.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::C_REF;
use recant_spice::bank_block_control::{self as bc, Pair, SCALES, Verdict};
use recant_spice::bank_card_key::{KEPT, model_text};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_margin::{self as bm, Error, Point, RAMPS};
use recant_spice::bank_one_mhz::{self as om, CM, STEADY};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::CONTACT_OHM_FIN;
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use recant_spice::bank_trap_g::{self as tg, GBase, RailGs, rises_evens};
use recant_spice::bank_trap_rails::{self as rl, Steady};
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::lal2::Family;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self as vf, Cond};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
/// At most 2 ngspice runs at once (this host's memory rule).
const WORKERS: usize = 2;
const RAMP: f64 = RAMPS[1];
/// The scales of the resolution sets.
const TINY: [f64; 4] = [0.01, 0.02, 0.03, 0.05];
/// The bench `G` constructions: bench (`LVT`, `SRAM`) × kind (costliest
/// rail, cell `Error::Evens`) × delivered term (`del0`, the block's).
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

/// The rotated 3-clock bench jobs of `es` at the `1 MHz` ramp.
fn evens_jobs(es: &[Even; TICKS]) -> Vec<(f64, Option<Error>)> {
    (0..TICKS)
        .map(|a| (RAMP, Some(Error::Evens(rl::rot_evens(es, a)))))
        .collect()
}

/// The runs `jobs` and the 3 references on the bench `b`, 2 at a time.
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

/// Every source group's net energy per cycle of a block run, J.
fn groups(b: &Block) -> f64 {
    let o = &b.outcome;
    [o.clocks, o.clamps, o.gated, o.extra, o.supply]
        .iter()
        .map(|f| f.net())
        .sum::<f64>()
        / o.cycles as f64
}

/// The bench's trapezoid delivered energy per op at the `1 MHz` ramp, J.
fn d_of(pts: &[Point]) -> f64 {
    let t = pts
        .iter()
        .find(|x| x.ramp == RAMP && x.error.is_none())
        .unwrap();
    t.outcome.power_clock().delivered / t.outcome.ops as f64
}

/// The plain bank's net energy per op over the trapezoid's delivered.
fn kept_share(pts: &[Point]) -> f64 {
    let p = pts
        .iter()
        .find(|x| x.ramp == RAMP && x.error == Some(Error::None))
        .unwrap();
    p.outcome.per_op() / d_of(pts)
}

fn span(g: [[f64; 2]; 2]) -> String {
    format!(
        "×{:.3}–{:.3} / ×{:.3}–{:.3}",
        g[0][0], g[0][1], g[1][0], g[1][1]
    )
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_block_moves_and_the_bench_bounds_are_checked_on_it() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let b_tt = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let sw = tco::measure_corner_switch(
        b_tt.tools(),
        &b_tt.setup.pair.nmos,
        CONTACT_OHM_FIN,
        0.60,
        25.0,
        Some(STORE.as_ref()),
    )
    .unwrap()
    .sw;
    let plain1 = Ctx::new(&tools, COSIM.as_ref(), 1).unwrap();
    let e = TrappedEnv::build(&plain1, COSIM.as_ref(), CM, sw, &CORNER_SAFE_BANK, false).unwrap();
    let vdd = e.trapped.pick.vdd;

    // #494's stored runs: the steady vectors and loss per case and rail,
    // and the 1 MHz ideal-trap base
    let mut st: Vec<Vec<Vec<Steady>>> = vec![vec![Vec::new(); TICKS]; 2];
    let mut loss = [[0.0; TICKS]; 2];
    for (ci, (s_ci, l_ci)) in st.iter_mut().zip(&mut loss).enumerate() {
        for p in 0..TICKS {
            for s in 0..om::seeds(p) {
                let cy = om::cap_run(&e, (ci, p, s), STORE.as_ref()).unwrap();
                let (mot, swl) = rl::steady_cap_loss(&cy, STEADY);
                l_ci[p] += (mot + swl) / om::seeds(p) as f64;
                s_ci[p].push(om::steady_of(&cy));
            }
        }
    }
    let base_sp: f64 = (0..TICKS)
        .map(|p| rl::steady_trap_loss(&om::ideal_run(&e, p, 0, STORE.as_ref()).unwrap(), STEADY))
        .sum();
    assert!((base_sp * 1e15 - 11.5159).abs() < 1e-4, "{base_sp}");
    let extra = |ci: usize| loss[ci].iter().sum::<f64>() - base_sp;
    let real: Vec<(usize, bool)> = vec![(0, false), (0, true), (1, false), (1, true)];
    let es = |ci: usize, w: bool| om::vectors(&st[ci], w, vdd);

    // the control sets (the u, w and S sets of case 1) and the resolution sets
    let s = es(1, true);
    let (u, w) = (s[2], s[5]);
    let mut ctl: Vec<(String, [Even; TICKS])> = SCALES
        .iter()
        .map(|&k| (format!("φ2 on all 8 ×{k}"), bc::uniform(u, k)))
        .collect();
    for k in [8.0, 16.0] {
        ctl.push((format!("φ5 on all 8 ×{k}"), bc::uniform(w, k)));
    }
    for k in [8.0, 16.0] {
        ctl.push((format!("S ×{k}"), bc::scaled(&s, k)));
    }
    let tiny: Vec<[Even; TICKS]> = [u, w]
        .iter()
        .flat_map(|&v| TINY.map(|k| bc::uniform(v, k)))
        .collect();
    eprintln!(
        "  u = φ2: k=2/4/6 {:.3}/{:.3}/{:.3} mV; w = φ5: {:.3}/{:.3}/{:.3} mV",
        u.amp[0] * vdd * 1e3,
        u.amp[1] * vdd * 1e3,
        u.amp[2] * vdd * 1e3,
        w.amp[0] * vdd * 1e3,
        w.amp[1] * vdd * 1e3,
        w.amp[2] * vdd * 1e3
    );

    // the benches: #494's LVT 0.70 V bench, and the pick's own bench (the
    // block's SRAM devices and card: its key holds the block's card)
    let lvt_b = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let sram_b = &e.ctx.bench;
    let card = model_text(sram_b.tools()).unwrap();
    assert_eq!(
        fingerprint(&card),
        KEPT[0].1,
        "the SRAM bench's card is the block's"
    );
    let mut jobs: Vec<_> = tiny.iter().flat_map(evens_jobs).collect();
    for x in ctl
        .iter()
        .map(|c| c.1)
        .chain(real.iter().map(|&(ci, wst)| es(ci, wst)))
    {
        jobs.extend(tg::bench_jobs(RAMP, &x));
    }
    let lvt = bench(&lvt_b, (FLAVOR, VDD), &jobs);
    let sram = bench(sram_b, (Flavor::Sram, vdd), &jobs);

    // the blocks: #494's 4 sets (stored), the control and resolution sets
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let base = block_of(&blks, Pattern::Random);
    let delivered = rl::rail_delivered(base);
    let real_b = blocks(
        &e,
        &real
            .iter()
            .map(|&(ci, wst)| es(ci, wst))
            .collect::<Vec<_>>(),
    );
    let ctl_b = blocks(&e, &ctl.iter().map(|x| x.1).collect::<Vec<_>>());
    let tiny_b = blocks(&e, &[tiny[0], tiny[TINY.len()]]);
    let (kept0, del0) = (e.kept0, e.del0);

    let price = |pts: &[Point], x: &[Even; TICKS]| {
        bc::predicted(&rises_evens(pts, RAMP, x).unwrap(), &delivered)
    };
    let two = |pts: &[Point]| bm::rise(pts, RAMP, Error::Phase(3, 2.0)).unwrap();
    eprintln!(
        "  bench D per op at the 1 MHz ramp: LVT 0.70 V {:.4} fJ, SRAM 0.60 V {:.4} fJ; plain bank kept share LVT {:.1} %, SRAM {:.1} %",
        d_of(&lvt) * 1e15,
        d_of(&sram) * 1e15,
        100.0 * kept_share(&lvt),
        100.0 * kept_share(&sram)
    );
    eprintln!(
        "\n  | control set | block Δkept/D (pt) | block, every source Δ/D (pt) | LVT 0.70 V price (pt) | SRAM 0.60 V price (pt) |"
    );
    eprintln!("  |---|---|---|---|---|");
    let (mut pl, mut ps, mut failed, mut ok) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for ((name, x), b) in ctl.iter().zip(&ctl_b) {
        if !b.outcome.functional() {
            eprintln!("  | {name} | the block fails its logic check | — | — | — |");
            failed.push(name.as_str());
            continue;
        }
        let br = bc::block_rise(rl::block_energy(b).1, kept0, del0);
        let all = (groups(b) - groups(base)) / del0;
        let (lp, sp) = (price(&lvt, x), price(&sram, x));
        eprintln!(
            "  | {name} | {:+.3} | {:+.3} | {:+.3} | {:+.3} |",
            100.0 * br,
            100.0 * all,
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
        "  resolution (pt of D): block {:.4}, LVT 0.70 V bench {:.4}, SRAM 0.60 V bench {:.4}; 3rd's 2° cost (ΔE/D): LVT {:.5}, SRAM {:.5}",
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
        "  price over the block's Δkept/D on the control sets: LVT ×{:.2} .. ×{:.2}, SRAM ×{:.2} .. ×{:.2}",
        ol.0, ol.1, os.0, os.1
    );
    eprintln!(
        "  verdict: block moves {}; LVT 0.70 V bench predicts the block: {} ({}/{} resolved agree); SRAM 0.60 V bench: {} ({}/{} resolved agree)",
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
    let mut tc_ctx = Ctx::new(&tools, COSIM.as_ref(), 1).unwrap();
    tc_ctx.design = e.trapped.clone();
    let rt = ph::measure(&tc_ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let eta = |d, cy, dr| ph::of_rails(d, cy, dr).eta;
    let gb = GBase {
        base: [Drivers::Each, Drivers::Shared]
            .map(|dr| cost::loss_per_op(kept0, del0, eta(&e.ctx.design, &rp[0].cycles, dr))),
        eta: [Drivers::Each, Drivers::Shared].map(|dr| eta(&e.trapped, &rt[0].cycles, dr)),
        kept0,
        del0,
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
    };
    let all0 = groups(base);
    let gb_all = GBase {
        base: gb.base.map(|b| b.map(|x| x + all0 - kept0)),
        kept0: all0,
        ..gb
    };
    let mut sets: Vec<(String, [Even; TICKS], &Block, f64)> = real
        .iter()
        .zip(&real_b)
        .map(|(&(ci, wst), b)| {
            (
                format!(
                    "{} {}",
                    om::cases()[ci].0,
                    if wst { "worst-k2" } else { "mean" }
                ),
                es(ci, wst),
                b,
                extra(ci),
            )
        })
        .collect();
    sets.extend(ok.iter().map(|(n, x, b)| (n.clone(), *x, *b, extra(1))));
    let mut holds = [true; 8];
    let mut whole = [[[f64::INFINITY, 0.0f64]; 2]; 10];
    let mut budget = 0.0f64;
    eprintln!(
        "\n  | set | block G low (Each / Shared) | {} |",
        KINDS.join(" | ")
    );
    eprintln!("  |---|---|{}", "---|".repeat(8));
    for (i, (name, x, b, xl)) in sets.iter().enumerate() {
        let (db, kb) = rl::block_energy(b);
        let gblk = gb.g(kb, db, *xl);
        let mut g = Vec::new();
        for pts in [&lvt, &sram] {
            let [single, evens] = tg::rises(pts, RAMP, x).unwrap();
            let gs = RailGs::new(&gb, &single, &evens, &delivered, (db, kb), *xl);
            let (cr, cell) = (
                rl::costliest(&single).1,
                rl::delivered_share(&evens, &delivered).1,
            );
            g.extend([
                gs.costliest.1,
                gs.cell,
                bc::of_rise_at(&gb, cr, db, *xl),
                bc::of_rise_at(&gb, cell, db, *xl),
            ]);
            if i < real.len() && std::ptr::eq(pts, &sram) {
                budget = budget.max(tg::worst_budget(&evens, two(&sram)).1);
            }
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
            let gall = gb_all.g(groups(b), db, *xl);
            for (k, gk) in g.iter().chain([&gblk, &gall]).enumerate() {
                for d in 0..2 {
                    whole[k][d] = [whole[k][d][0].min(gk[d][0]), whole[k][d][1].max(gk[d][1])];
                }
            }
        }
    }
    eprintln!(
        "  on #494's 4 sets: block G {}; block G with every source {}",
        span(whole[8]),
        span(whole[9])
    );
    for k in 0..8 {
        eprintln!(
            "  {}: {} on #494's 4 sets; a lower bound of the block G on all {} measured sets: {}",
            KINDS[k],
            span(whole[k]),
            sets.len(),
            holds[k]
        );
    }
    eprintln!(
        "  SRAM bench: worst Evens budget on #494's 4 sets {budget:+.3}× of its own 3rd-harmonic 2° cost"
    );
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));

    // the control's result (the rule of `bank_block_control`, set before
    // the runs): the block moves, monotonically on φ2
    assert!(vs.moves && vl.moves);
    let b: Vec<f64> = pl.iter().map(|p| p.block).collect();
    assert!(b[..SCALES.len()].windows(2).all(|x| x[1] > x[0]), "{b:?}");
    assert_eq!(failed, ["φ5 on all 8 ×16", "S ×16"]);
    // neither bench predicts the block
    assert_eq!((vl.predicts(), vl.agree, vl.resolved), (false, 0, 6));
    assert_eq!((vs.predicts(), vs.agree, vs.resolved), (false, 0, 5));
    // only the LVT bench's G kinds are below the block G on every measured
    // set; no SRAM bench G kind is
    assert_eq!(holds, [true, true, true, true, false, false, false, false]);
    // replay checks of the printed figures
    let pt = |x: f64, want: f64, tol: f64| assert!((100.0 * x - want).abs() < tol, "{x} {want}");
    for (x, want) in b.iter().zip([0.014, 0.085, 0.262, 1.053, 0.192, 0.391]) {
        pt(*x, want, 5e-4);
    }
    for (x, want) in pl
        .iter()
        .zip([0.858, 5.713, 16.801, 52.643, 20.635, 12.925])
    {
        pt(x.price, want, 5e-4);
    }
    for (x, want) in ps
        .iter()
        .zip([-0.047, -0.212, -0.377, -0.257, 0.897, 0.088])
    {
        pt(x.price, want, 5e-4);
    }
    assert!(
        (ol.0 - 33.09).abs() < 5e-3 && (ol.1 - 107.58).abs() < 5e-3,
        "{ol:?}"
    );
    pt(res_b, 0.0045, 5e-5);
    pt(res_l, 0.0403, 5e-5);
    pt(res_s, 0.0029, 5e-5);
    assert!((kept_share(&lvt) - 0.751).abs() < 5e-4 && (kept_share(&sram) - 0.056).abs() < 5e-4);
    assert!((d_of(&sram) * 1e15 - 0.0895).abs() < 5e-5 && (two(&sram) - 0.00056).abs() < 5e-6);
    assert!((budget - 1.379).abs() < 5e-4, "{budget}");
    let near = |g: [[f64; 2]; 2], w: [f64; 4]| {
        (g[0][0] - w[0]).abs() < 5e-4
            && (g[0][1] - w[1]).abs() < 5e-4
            && (g[1][0] - w[2]).abs() < 5e-4
            && (g[1][1] - w[3]).abs() < 5e-4
    };
    assert!(
        near(whole[8], [0.962, 0.973, 0.959, 0.963]),
        "block {:?}",
        whole[8]
    );
    assert!(
        near(whole[0], [0.838, 0.883, 0.831, 0.864]),
        "LVT costliest {:?}",
        whole[0]
    );
    assert!(
        near(whole[1], [0.886, 0.939, 0.880, 0.924]),
        "LVT cell {:?}",
        whole[1]
    );
    assert!(
        near(whole[9], [0.963, 0.975, 0.960, 0.965]),
        "every source {:?}",
        whole[9]
    );
}
