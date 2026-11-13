//! The directional trim at `10 MHz` (`+286 ppm` read `+25 %`, `Code(169)`,
//! #491): `#142`'s `G` from each rail's own cell bench cost, from the
//! costliest rail and from the cell `Error::Evens` bench beside the 8-phase
//! block's, and #486's check "block `G` not below the single-rail bound"
//! (issue #494). `φ2` from #491's 3 stored SPICE runs, the other 7 rails
//! from the rail model (as #491's `10 MHz` `G`); the base is #486's 24
//! stored SPICE ideal-trap runs.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Ctx, block_of};
use recant_spice::bank_even as be;
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, DEFAULT_BANK, PREBIAS_PPM,
};
use recant_spice::bank_trap_cap_run::TrapCapCycle;
use recant_spice::bank_trap_corners::{self as tco, CapJobSpec, TrappedEnv};
use recant_spice::bank_trap_g::{self as tg, GBase, RailGs};
use recant_spice::bank_trap_rails as rl;
use recant_spice::bank_trap_run::{self as tr, Trapped};
use recant_spice::bank_trap_trim::Trim;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self as vf, Cond};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
const STEADY: usize = 512;
const SEED_BASE: u64 = 0x478;
/// At most 2 ngspice runs at once (this host's memory rule).
const WORKERS: usize = 2;
const DIR10: &str = "10MHz dir +286+25%";

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn directional_trim_g_from_the_costliest_rail_and_the_cell_bench() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let b_tt = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let sw = tco::measure_corner_switch(
        b_tt.tools(),
        &b_tt.setup.pair.nmos,
        CONTACT_OHM_FIN,
        0.70,
        25.0,
        Some(STORE.as_ref()),
    )
    .unwrap()
    .sw;
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let envs = [TrappedEnv::build(&plain, COSIM.as_ref(), CM, sw, &DEFAULT_BANK, false).unwrap()];
    let e = &envs[0];
    let vdd = e.trapped.pick.vdd;
    let (ppm, trim) = (
        286.0,
        tco::directional_trim(286.0, 0.25, BIAS_12_PCT, PREBIAS_PPM),
    );
    let specs: Vec<CapJobSpec> = (0..3)
        .map(|seed| CapJobSpec {
            env_idx: 0,
            tag: DIR10,
            ph: 2,
            ppm,
            trim,
            seed,
        })
        .collect();
    let done =
        tco::run_cap_jobs(&envs, &specs, CYCLES, SEED_BASE, WORKERS, STORE.as_ref()).unwrap();
    let code = tc::pick_code(&e.trapped, e.bank, &e.sw, ppm, trim);
    assert_eq!(code, tc::CapCode::Code(169));
    let act = CapAct::new(e.bank, &e.sw, code);
    let pl = tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm);
    let sts: Vec<_> = done
        .iter()
        .map(|cy| {
            let t: Vec<_> = cy.iter().map(TrapCapCycle::as_trap_cycle).collect();
            rl::steady(&t, STEADY)
        })
        .collect();
    let phi2_loss = done
        .iter()
        .map(|cy| {
            let (m, s) = rl::steady_cap_loss(cy, STEADY);
            m + s
        })
        .sum::<f64>()
        / done.len() as f64;
    // the rail model on every rail, φ2's SPICE vector (largest k = 2 over
    // its 3 seeds) in place of φ2: #491's 10 MHz vectors
    let es = |worst: bool| -> [Even; TICKS] {
        let mut v = e.model_evens(&pl, act);
        let x: Vec<[Cx; 3]> = sts
            .iter()
            .map(|s| if worst { s.worst } else { s.mean })
            .collect();
        v[2] = be::even_of(rl::largest(&x), vdd);
        v
    };
    let loss8: f64 = (0..TICKS)
        .map(|p| {
            if p == 2 {
                phi2_loss
            } else {
                let (m, s) =
                    tc::trap_cap_loss(&e.trapped, &pl, act, e.model_phasors(&pl, act, p).0);
                m + s
            }
        })
        .sum();
    // #486's 24 stored SPICE ideal-trap runs (3 seeds per rail)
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
    let extra = loss8 - base;
    eprintln!(
        "  10MHz directional Code(169): 8-rail loss {:.3} fJ (φ2 SPICE, 7 rails model), ideal-trap base {:.3} fJ (SPICE), Δloss {:+.3} fJ",
        loss8 * 1e15,
        base * 1e15,
        extra * 1e15
    );

    let sets = [(false, es(false)), (true, es(true))];
    let mut bj = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
    }
    for (_, set) in &sets {
        bj.extend(tg::bench_jobs(RAMPS[0], set));
        bj.extend((0..TICKS).map(|a| (RAMPS[1], Some(Error::Evens(rl::rot_evens(set, a))))));
    }
    let pts: Vec<_> = bj
        .chunks(WORKERS)
        .flat_map(|ch| bm::measure_jobs(&tools, MARGIN.as_ref(), ch).unwrap())
        .collect();
    let two = RAMPS.map(|ramp| bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap());

    let mut tc_ctx = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    tc_ctx.design = e.trapped.clone();
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let delivered = rl::rail_delivered(block_of(&blks, Pattern::Random));
    let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let rt = ph::measure(&tc_ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let eta = |d, cy, dr| ph::of_rails(d, cy, dr).eta;
    let drivers = [Drivers::Each, Drivers::Shared];
    let gb = GBase {
        base: drivers
            .map(|dr| cost::loss_per_op(e.kept0, e.del0, eta(&e.ctx.design, &rp[0].cycles, dr))),
        eta: drivers.map(|dr| eta(&e.trapped, &rt[0].cycles, dr)),
        kept0: e.kept0,
        del0: e.del0,
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
    };
    // the base block's kept and delivered energy per cycle (the G's kept0
    // and D at this pick)
    eprintln!(
        "  10MHz base block: kept0={:.4} fJ D={:.4} fJ (kept0/D {:.2}%), C_T Vdd²={:.1} pJ",
        e.kept0 * 1e15,
        e.del0 * 1e15,
        100.0 * e.kept0 / e.del0,
        gb.ct_v2 * 1e12
    );
    // replay check of the printed kept0 and D (4 decimals, fJ)
    assert!(
        (e.kept0 * 1e15 - 0.1478).abs() < 5e-5 && (e.del0 * 1e15 - 10.5896).abs() < 5e-5,
        "{} {}",
        e.kept0,
        e.del0
    );
    // replay check: #398's trapped coupled decks at the 10 MHz pick
    for (got, w) in gb.eta.iter().zip([[0.97477, 0.98632], [0.98387, 0.98859]]) {
        assert!(
            (0..2).all(|i| (got[i] - w[i]).abs() <= 5e-6),
            "η {got:?} vs {w:?}"
        );
    }
    let timings: Vec<_> = sets
        .iter()
        .map(|(_, s)| e.ctx.timing.with_shape(Shape::Evens(e.trapped.bank, *s)))
        .collect();
    let ev_b = e
        .ctx
        .blocks_at(COSIM.as_ref(), Pattern::Random, &timings)
        .unwrap();
    let mut fails = Vec::new();
    let mut lows = [[f64::INFINITY; 2]; 3];
    for ((worst, set), blk) in sets.iter().zip(&ev_b) {
        let kind = if *worst { "worst-k2" } else { "mean" };
        assert!(blk.outcome.functional(), "{kind} block failed");
        let [single, evens] = tg::rises(&pts, RAMPS[0], set).unwrap();
        let ev1 = tg::rises_evens(&pts, RAMPS[1], set).unwrap();
        let gs = RailGs::new(
            &gb,
            &single,
            &evens,
            &delivered,
            rl::block_energy(blk),
            extra,
        );
        if gs.block_below_bound() {
            fails.push(format!("{kind}: block G below the single-rail bound"));
        }
        eprintln!("\n  10MHz directional {kind} (φ2 SPICE, 7 rails model):");
        eprintln!(
            "  | rail | k=2 (mV) | cell bench ΔE/D, one rail (10 MHz ramp) | Evens budget 10 / 1 MHz ramp | own-rail G Each | own-rail G Shared |"
        );
        eprintln!("  |---|---|---|---|---|---|");
        for a in 0..TICKS {
            eprintln!(
                "  | φ{a} | {:.3} | {:+.5} | {:+.3}× / {:+.3}× | ×{:.3}–{:.3} | ×{:.3}–{:.3} |",
                set[a].amp[0] * vdd * 1e3,
                single[a],
                evens[a] / two[0],
                ev1[a] / two[1],
                gs.own[a][0][0],
                gs.own[a][0][1],
                gs.own[a][1][0],
                gs.own[a][1][1]
            );
        }
        let (cr, cg) = gs.costliest;
        assert_eq!(cr, 2, "{kind}: the costliest rail");
        let (_, kb) = rl::block_energy(blk);
        eprintln!(
            "  G {kind}: costliest φ{cr} ×{:.3}–{:.3} / ×{:.3}–{:.3}; cell Evens ×{:.3}–{:.3} / ×{:.3}–{:.3}; block ×{:.3}–{:.3} / ×{:.3}–{:.3} (Each / Shared); block Δkept/D {:+.3} pt",
            cg[0][0],
            cg[0][1],
            cg[1][0],
            cg[1][1],
            gs.cell[0][0],
            gs.cell[0][1],
            gs.cell[1][0],
            gs.cell[1][1],
            gs.block[0][0],
            gs.block[0][1],
            gs.block[1][0],
            gs.block[1][1],
            100.0 * (kb - e.kept0) / e.del0
        );
        for (k, g) in [cg, gs.cell, gs.block].iter().enumerate() {
            lows[k] = [lows[k][0].min(g[0][0]), lows[k][1].min(g[1][0])];
        }
        // the costliest rail bounds every own-rail G from below
        assert!(
            gs.own
                .iter()
                .all(|o| o[0][0] >= cg[0][0] && o[1][0] >= cg[1][0])
        );
    }
    eprintln!(
        "  lowest G (Each, Shared): costliest {:.3?} cell {:.3?} block {:.3?}",
        lows[0], lows[1], lows[2]
    );
    // replay checks of the printed figures (3 decimals): the costliest rail,
    // the cell bench and #491's block G at this case
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 5e-4 && (a[1] - b[1]).abs() < 5e-4;
    assert!(near(lows[0], [0.872, 0.857]), "costliest {:?}", lows[0]);
    assert!(near(lows[1], [0.901, 0.889]), "cell {:?}", lows[1]);
    assert!(near(lows[2], [0.941, 0.933]), "block {:?}", lows[2]);
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
