//! Goal 3 steady benches (Part 1) of issue #524 (`cell_steady::measure` at `tick/3200`):
//! - #383's 5 non-equal joint cases (`CASES[..5]`) on steady `LVT 0.70 V` & `SRAM_070` / `SRAM_060`
//! - Steady `READING_C` verification and `SEARCHED_070` / `SEARCHED_060` split `(t, nom)` vs `(nom, t)`
//! - Rail-alone target search (`bank_target::search` using `cell_steady` `(t_trial, t_nom)`) judged
//!   by the 8-phase steady block (`after_waves = 1`).

#[cfg(feature = "opt-in")]
use recant_spice::{
    asap7::{self, Flavor},
    bank::C_REF,
    bank_card_key::model_text,
    bank_cosim_jobs::Ctx,
    bank_margin::{Error, Point},
    bank_margins as ms, bank_one_mhz as om,
    bank_phases::{self as ph, Drivers},
    bank_step::kept_card,
    bank_target::Params,
    bank_trap_cap::CONTACT_OHM_FIN,
    bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv},
    bank_trap_g::GBase,
    bank_trap_rails as rl,
    cell_steady::Steady,
    clocks::TICKS,
    lal2_sweep::{FLAVOR, VDD},
    s2lal_cache::Cache,
    s2lal_sweep::Bench,
    steady_lvt as sl,
    steady_margins::{self as sm, COST, LVT_ANCHOR, points},
    vdd_flavor::{self as vf, Cond},
};
use recant_spice::{
    bank_cosim::Pattern,
    bank_margin::RAMPS,
    bank_step::Step,
    bank_target as bt, cell_steady,
    clocks::{Shape, Timing},
    harmonic::Bank,
    lal2::Family,
    lal2_sweep::CELL,
};
#[cfg(feature = "opt-in")]
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[cfg(feature = "opt-in")]
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
#[cfg(feature = "opt-in")]
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
#[cfg(feature = "opt-in")]
const TRAP: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
const FINE: Step = Step::trap(3200);
#[cfg(feature = "opt-in")]
const SCREEN: Step = Step::trap(100);
#[cfg(feature = "opt-in")]
const TOP: usize = 4;

#[cfg(feature = "opt-in")]
fn run_fine(b: &Bench, vdd: f64, jobs: &[(f64, Option<Error>)]) -> Vec<(Point, Steady)> {
    let r = sm::measure(b, (vdd, true), Path::new(STORE), jobs, FINE).unwrap();
    for (p, s) in &r {
        assert!(s.conserved(1e-6), "{:?}: not conserved", p.error);
        assert!(s.drift().unwrap() < 1e-4, "{:?}: not settled", p.error);
    }
    r
}

#[cfg(feature = "opt-in")]
fn screen_joint(
    b: &Bench,
    (vdd, ramp): (f64, f64),
    set: ms::Set,
    (p, a): (f64, f64),
) -> (f64, f64, (u8, u8)) {
    let n = |x: f64| if x == 0.0 { 1u8 } else { 16 };
    let pats: Vec<(u8, u8)> = (0..n(p))
        .flat_map(|f| (0..n(a)).map(move |g| (f, g)))
        .collect();
    let e = |(f, g): (u8, u8)| Error::Joint {
        set,
        phase: p,
        amp: a,
        pflip: f,
        aflip: g,
    };
    let base = |r: f64| {
        vec![
            (r, None),
            (r, Some(Error::None)),
            (r, Some(Error::Phase(3, 2.0))),
        ]
    };
    let (w100, top) = if pats.len() > 16 {
        let mut jobs = base(ramp);
        jobs.extend(pats.iter().map(|&x| (ramp, Some(e(x)))));
        let pts = points(&sm::measure(b, (vdd, false), Path::new(STORE), &jobs, SCREEN).unwrap());
        let u = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
        let mut by: Vec<(f64, (u8, u8))> = pats
            .iter()
            .map(|&x| (ms::rise_of(&pts, ramp, e(x)).unwrap() / u, x))
            .collect();
        by.sort_by(|x, y| y.0.total_cmp(&x.0));
        (
            by[0].0,
            by.into_iter().take(TOP).map(|x| x.1).collect::<Vec<_>>(),
        )
    } else {
        (f64::NAN, pats)
    };
    let mut fj = base(ramp);
    fj.extend(top.iter().map(|&x| (ramp, Some(e(x)))));
    let fp = points(&run_fine(b, vdd, &fj));
    let fu = ms::rise_of(&fp, ramp, Error::Phase(3, 2.0)).unwrap();
    let (w, at) = top
        .iter()
        .map(|&x| (ms::rise_of(&fp, ramp, e(x)).unwrap() / fu, x))
        .fold((f64::MIN, (0, 0)), |m, x| if x.0 > m.0 { x } else { m });
    (w100, w, at)
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_joint_nonequal_and_reading_c() {
    let tools = asap7::tools_dir();
    let b_lvt = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let mut cache = Cache::open(Some(Path::new(COSIM).join("bench.tsv"))).unwrap();
    let b_sram = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();

    eprintln!(
        "### #383 non-equal joint cases (CASES[..5]) on steady LVT 0.70 V and pick SRAM (tick/3200):"
    );
    for &(p, a) in &sl::CASES[..5] {
        for (lbl, b, vdd, ramp, set) in [
            ("LVT 0.70 V 10 MHz", &b_lvt, VDD, RAMPS[0], ms::LVT_070.set),
            ("LVT 0.70 V  1 MHz", &b_lvt, VDD, RAMPS[1], ms::LVT_070.set),
            (
                "SRAM 0.70 V 10 MHz",
                &b_sram,
                0.70,
                RAMPS[0],
                ms::SRAM_070.set,
            ),
            (
                "SRAM 0.60 V  1 MHz",
                &b_sram,
                0.60,
                RAMPS[1],
                ms::SRAM_060.set,
            ),
        ] {
            let (w100, w, at) = screen_joint(b, (vdd, ramp), set, (p, a));
            eprintln!(
                "  | {lbl} | ({p:.2}, {a:.2}) | worst={w:.4}× (pat={at:?}) | screen={w100:.4}× |"
            );
        }
    }

    // Verify steady READING_C and SEARCHED_070/060 split (t, nom) vs (nom, t)
    for (i, (label, vdd, ramp, tg)) in [
        ("10 MHz SRAM 0.70 V", 0.70, RAMPS[0], bt::SEARCHED_070),
        (" 1 MHz SRAM 0.60 V", 0.60, RAMPS[1], bt::SEARCHED_060),
    ]
    .into_iter()
    .enumerate()
    {
        let mut jobs = vec![
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ];
        jobs.extend(Error::all().into_iter().map(|e| (ramp, Some(e))));
        let pts = points(&run_fine(&b_sram, vdd, &jobs));
        let cs = ms::curves(&pts, ramp).unwrap();
        let rc_set = ms::set_at(
            &cs,
            ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap() * (LVT_ANCHOR[i] / COST[i]),
        );
        let c_diff: f64 = rc_set
            .iter()
            .zip(&ms::READING_C[i].set)
            .map(|(a, b)| (a.1 - b.1).abs().max((a.2 - b.2).abs()))
            .fold(0.0, f64::max);
        let (_, cw_own, cpat) = screen_joint(&b_sram, (vdd, ramp), rc_set, (0.15, 0.15));
        let cw_lvt = cw_own * (COST[i] / LVT_ANCHOR[i]);
        eprintln!(
            "### {label} steady READING_C check: max_diff={c_diff:.4} (old={:?}, steady={rc_set:?}, worst={cw_lvt:.3} pat={cpat:?} even={:.3}; old_worst={:.3})",
            sm::END_EFFECT_C[i].set,
            1.0 - cw_lvt,
            sm::END_EFFECT_C[i].worst
        );
        assert!(
            c_diff < 1e-9,
            "READING_C not pinned to steady tick/3200: {rc_set:?}"
        );
        assert!(
            (cw_lvt - ms::READING_C[i].worst).abs() < 0.002,
            "READING_C worst mismatch"
        );

        let t_nom = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let t_tg = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(bt::bank_of(&tg)));
        let t_tr = Timing::new(vdd, ramp).with_shape(Shape::Trapezoid);
        let s_tr = cell_steady::measure(
            &b_sram,
            (CELL, true),
            Path::new(STORE),
            (&t_tr, &t_tr),
            FINE,
        )
        .unwrap();
        let s_nn = cell_steady::measure(
            &b_sram,
            (CELL, true),
            Path::new(STORE),
            (&t_nom, &t_nom),
            FINE,
        )
        .unwrap();
        let s_tn = cell_steady::measure(
            &b_sram,
            (CELL, true),
            Path::new(STORE),
            (&t_tg, &t_nom),
            FINE,
        )
        .unwrap();
        let s_nt = cell_steady::measure(
            &b_sram,
            (CELL, true),
            Path::new(STORE),
            (&t_nom, &t_tg),
            FINE,
        )
        .unwrap();
        let s_tt = cell_steady::measure(
            &b_sram,
            (CELL, true),
            Path::new(STORE),
            (&t_tg, &t_tg),
            FINE,
        )
        .unwrap();
        let d = s_tr.delivered();
        let pt = |x: &Steady| 100.0 * (x.per_op() - s_nn.per_op()) / d;
        eprintln!(
            "  {label} SEARCHED split (Δpt vs nominal): (t,nom)={:+.4} (nom,t)={:+.4} (t,t)={:+.4}",
            pt(&s_tn),
            pt(&s_nt),
            pt(&s_tt)
        );
    }
}

#[cfg(feature = "opt-in")]
fn eval_rail_alone(
    b: &Bench,
    vdd: f64,
    ramp: f64,
    base_per_op: f64,
    d: f64,
    ps: &[Params],
) -> Vec<Option<f64>> {
    let t_nom = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(Bank::ideal(9)));
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; ps.len()]);
    std::thread::scope(|sc| {
        for _ in 0..2 {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(p) = ps.get(i) else { break };
                    let t_tr = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(bt::bank_of(p)));
                    let r = cell_steady::measure(
                        b,
                        (CELL, false),
                        Path::new(STORE),
                        (&t_tr, &t_nom),
                        FINE,
                    );
                    let val = r.ok().and_then(|s| {
                        (s.outcome.functional() && s.outcome.tracks())
                            .then(|| (s.per_op() - base_per_op) / d)
                    });
                    out.lock().unwrap()[i] = Some(val);
                }
            }));
        }
    });
    out.into_inner()
        .unwrap()
        .into_iter()
        .map(Option::unwrap)
        .collect()
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_rail_alone_target_search_and_block() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(Path::new(COSIM).join("bench.tsv"))).unwrap();
    let b = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();

    for (pick, label, vdd, ramp) in [
        (0, "10 MHz SRAM 0.70 V", 0.70, RAMPS[0]),
        (1, " 1 MHz SRAM 0.60 V", 0.60, RAMPS[1]),
    ] {
        let t_nom = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let t_trap = Timing::new(vdd, ramp).with_shape(Shape::Trapezoid);
        let s_trap = cell_steady::measure(
            &b,
            (CELL, false),
            Path::new(STORE),
            (&t_trap, &t_trap),
            FINE,
        )
        .unwrap();
        let s_nom =
            cell_steady::measure(&b, (CELL, false), Path::new(STORE), (&t_nom, &t_nom), FINE)
                .unwrap();
        let d = s_trap.delivered();
        let rc = ramp / t_nom.cycle();
        let v0 = (s_nom.per_op() - s_trap.per_op()) / d;
        let mut eval = |ps: &[Params]| eval_rail_alone(&b, vdd, ramp, s_trap.per_op(), d, ps);
        let found = bt::search(
            [0.0; 8],
            v0,
            &|p| bt::meets(&bt::bank_of(p), rc, vdd).is_ok(),
            &mut eval,
        );
        let want_best = [bt::RAIL_SEARCHED_070, bt::RAIL_SEARCHED_060][pick];
        assert_eq!(found.best, want_best, "{label}: rail search moved");
        eprintln!(
            "### {label} rail-alone target search (tick/3200): nominal ΔE/D={:+.4} pt -> best={:?} ΔE/D={:+.4} pt (gain {:+.4} pt, runs={}, capped={})",
            100.0 * v0,
            found.best,
            100.0 * found.value,
            100.0 * (found.value - v0),
            found.runs,
            found.capped
        );

        // Judge on 8-phase steady block (after_waves = 1) + block G
        let mut cx = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
        kept_card(&model_text(cx.bench.tools()).unwrap()).unwrap();
        cx.after_waves = 1;
        let t_best = cx
            .timing
            .with_shape(Shape::Harmonic(bt::bank_of(&found.best)));
        let mut cx_rail = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
        cx_rail.after_waves = 1;
        cx_rail.gates = Some(cx.timing);
        let blks = cx
            .blocks_at(COSIM.as_ref(), Pattern::Random, &[cx.timing, t_best])
            .unwrap();
        let blk_rail_only = cx_rail
            .blocks_at(COSIM.as_ref(), Pattern::Random, &[t_best])
            .unwrap();
        let (d0, k0) = rl::block_energy(&blks[0]);
        let (db, kb) = rl::block_energy(&blks[1]);
        let (dr, kr) = rl::block_energy(&blk_rail_only[0]);

        let sw = tco::measure_corner_switch(
            cx.bench.tools(),
            &cx.bench.setup.pair.nmos,
            CONTACT_OHM_FIN,
            vdd,
            25.0,
            Some(TRAP.as_ref()),
        )
        .unwrap()
        .sw;
        let plain = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
        let env = TrappedEnv::build(&plain, COSIM.as_ref(), om::CM, sw, &CORNER_SAFE_BANK, false)
            .unwrap();
        let base_blks = env
            .ctx
            .blocks_for(COSIM.as_ref(), &[Pattern::Random])
            .unwrap();
        let mut tc = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
        tc.design = env.trapped.clone();
        tc.threads = 1;
        let rt = ph::measure(&tc, COSIM.as_ref(), &base_blks, &[Pattern::Random], 6).unwrap();
        let blk_t = plain
            .blocks_at(COSIM.as_ref(), Pattern::Random, &[t_best])
            .unwrap();
        let mut tct = Ctx::new(&tools, COSIM.as_ref(), pick).unwrap();
        tct.design = env.trapped.clone();
        tct.design.bank = bt::bank_of(&found.best);
        tct.timing = t_best;
        tct.threads = 1;
        let rtt = ph::measure(&tct, COSIM.as_ref(), &blk_t, &[Pattern::Random], 6).unwrap();
        assert!(rt[0].outcome.functional() && rtt[0].outcome.functional());
        let drs = [Drivers::Each, Drivers::Shared];
        let t_eta = drs.map(|x| ph::of_rails(&env.trapped, &rt[0].cycles, x).eta);
        let best_eta = drs.map(|x| ph::of_rails(&tct.design, &rtt[0].cycles, x).eta);
        let gb_nom = GBase {
            base: [0, 1].map(|d| [0, 1].map(|s| k0 + (1.0 - t_eta[d][s]) * d0)),
            eta: t_eta,
            kept0: k0,
            del0: d0,
            ct_v2: TICKS as f64 * (env.trapped.c0() + C_REF) * vdd * vdd,
        };
        let gb_best = GBase {
            eta: best_eta,
            ..gb_nom
        };
        eprintln!(
            "  8-phase steady block judge: ok={} del={:.4}× kept={:.4}->{:.4} pt (Δ={:+.4} pt, rail-only ok={} del={:.4}× kept={:.4} pt Δ={:+.4} pt)\n    eta_nom={t_eta:.5?} -> eta_best={best_eta:.5?} | G_rel_nom={:.5?} -> G_rel_best={:.5?}",
            blks[1].outcome.functional(),
            db / d0,
            100.0 * k0 / d0,
            100.0 * kb / d0,
            100.0 * (kb - k0) / d0,
            blk_rail_only[0].outcome.functional(),
            dr / d0,
            100.0 * kr / d0,
            100.0 * (kr - k0) / d0,
            gb_nom.g(k0, d0, 0.0),
            gb_best.g(kb, db, 0.0),
        );
    }
}

#[test]
fn target_search_cell_and_block_decks_are_periodic() {
    use recant_spice::bank_cosim_jobs::{block_body, block_chain};
    use recant_spice::bank_cosim_run::BLOCK_WAVES;
    use recant_spice::bank_steady::not_periodic;
    use recant_spice::devices::{Device, Pair};
    use recant_spice::s2lal_bench::Setup;
    use recant_spice::s2lal_load::Fanout;

    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let pair = Pair {
        nmos: d("nmos_sram"),
        pmos: d("pmos_sram"),
    };
    let setup = Setup {
        pair: pair.clone(),
        temp: 25.0,
        gate_cap: 1e-16,
        fanout: Fanout::Buffer,
        family: Family::Lal2,
    };
    for (vdd, ramp, p) in [
        (0.70, RAMPS[0], bt::RAIL_SEARCHED_070),
        (0.60, RAMPS[1], bt::RAIL_SEARCHED_060),
        (0.70, RAMPS[0], bt::SEARCHED_070),
        (0.60, RAMPS[1], bt::SEARCHED_060),
    ] {
        let nom = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let tg = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(bt::bank_of(&p)));
        for (r, g) in [(&tg, &nom), (&nom, &tg), (&tg, &tg)] {
            let dk = cell_steady::deck(&setup, (CELL, true), (r, g), FINE);
            assert!(
                cell_steady::periodic(&dk, r, g).is_empty(),
                "{p:?} not periodic"
            );
        }
        let chain = block_chain(Pattern::Random, false, 1);
        let blk = block_body((&chain, &pair, None), (&tg, None), None);
        let w = (
            BLOCK_WAVES as f64 * nom.cycle(),
            (BLOCK_WAVES + 1) as f64 * nom.cycle(),
        );
        let bad: Vec<String> = not_periodic(&blk, w, tg.tick() / 40.0, cell_steady::SLACK)
            .into_iter()
            .filter(|n| n.starts_with("Vph") || n.starts_with("Vcl"))
            .collect();
        assert!(bad.is_empty(), "{p:?} block clocks non-periodic: {bad:?}");
    }
}
