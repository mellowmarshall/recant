//! Goal 3 caller steady checks of issue #524:
//! - `bank_relock_sweep` judged on `SRAM_070` / `SRAM_060` (150 disjoint model runs)
//! - `#269` (`lal2_report`) remaining ramps (`100 ps, 1 ns, 20 ns, 30 ns, 50 ns`) & Lanczos `[7, 9, 11]`
//! - `#105` (`s2lal_sweep`) remaining 6 ramps (`10 ps, 20 ps, 50 ps, 200 ps, 500 ps, 2 ns`)
//! - `#274` (`lal2_clampgen`) `track` at SRAM picks & 4-cell steady table at `tick/3200` (`10 MHz 0.70 V`, `1 MHz 0.60 V`, `1 MHz 0.65 V`).

#[cfg(feature = "opt-in")]
use recant_spice::{
    asap7::{self, Flavor},
    bank_card_key::model_text,
    cell_steady::Steady,
    lal2_clampgen::{self as clampgen, FINS, SHARE},
    lal2_sweep::{FLAVOR, RAMPS as LAL2_RAMPS},
    s2lal_cache::Cache,
    s2lal_sweep::{Bench, RAMPS as S2_RAMPS},
    vdd_flavor::{self as vf, Cond},
};
use recant_spice::{
    bank_step::Step,
    cell_steady,
    clocks::{Shape, Timing},
    harmonic::Bank,
    lal2::Family,
    lal2_sweep::{CELL, LANCZOS_ORDERS, VDD},
    s2lal::Cell,
    steady_picks as sp,
    vdd_flavor_pick::DATAPATH_CELLS,
};
#[cfg(feature = "opt-in")]
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[cfg(feature = "opt-in")]
const CALLERS_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-callers");
#[cfg(feature = "opt-in")]
const PICKS_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-picks");
const FINE: Step = Step::trap(3200);

#[cfg(feature = "opt-in")]
fn run_steady(b: &Bench, dir: &str, jobs: &[(Cell, Timing, usize)], workers: usize) -> Vec<Steady> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&(cell, t, after)) = jobs.get(i) else {
                        break;
                    };
                    let r = cell_steady::measure_after(
                        b,
                        (cell, true),
                        dir.as_ref(),
                        (&t, &t),
                        (FINE, after),
                    );
                    out.lock().unwrap()[i] = Some(r);
                }
            }));
        }
    });
    let v: Vec<Steady> = out
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap().unwrap())
        .collect();
    for (s, &(c, t, a)) in v.iter().zip(jobs) {
        assert!(s.conserved(1e-6), "{c:?} {t:?}: not conserved");
        if a == 1 {
            assert!(s.drift().unwrap() < 1e-4, "{c:?} {t:?}: not settled");
        }
    }
    v
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_lal2_and_s2lal_remaining() {
    let b_lal2 = Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::Lal2);
    // Remaining ramps for #269 plain N=5,7,9,11 + Lanczos N=7,9,11 on all 7 LAL2_RAMPS
    let mut jobs = Vec::new();
    for &ramp in &LAL2_RAMPS {
        let t = Timing::new(VDD, ramp);
        for a in [0, 1] {
            jobs.push((CELL, t, a));
            if !matches!(ramp, 10e-9 | 100e-9) {
                for n in [5, 7, 9, 11] {
                    jobs.push((CELL, t.with_shape(Shape::Harmonic(Bank::ideal(n))), a));
                }
            }
            for n in LANCZOS_ORDERS {
                jobs.push((CELL, t.with_shape(Shape::Harmonic(Bank::lanczos(n))), a));
            }
        }
    }
    let res = run_steady(&b_lal2, CALLERS_STORE, &jobs, 2);
    let get = |t: Timing, a: usize| -> &Steady {
        let idx = jobs
            .iter()
            .position(|&(c, tt, aa)| c == CELL && tt == t && aa == a)
            .unwrap();
        &res[idx]
    };
    let loss = |s: &Steady, tr: &Steady| 100.0 * (s.per_op() - tr.per_op()) / tr.delivered();
    eprintln!(
        "### #269 remaining plain ramps & Lanczos (LVT 0.70 V buffer, tick/3200, pt of D: old -> steady):"
    );
    for &ramp in &LAL2_RAMPS {
        let t = Timing::new(VDD, ramp);
        if !matches!(ramp, 10e-9 | 100e-9) {
            for n in [5, 7, 9, 11] {
                let s = t.with_shape(Shape::Harmonic(Bank::ideal(n)));
                let (o, st) = (loss(get(s, 0), get(t, 0)), loss(get(s, 1), get(t, 1)));
                eprintln!(
                    "  | plain N={n:2} | ramp {ramp:e} | {o:+.4} -> {st:+.4} (Δ {:+.4}) |",
                    st - o
                );
            }
        }
        for n in LANCZOS_ORDERS {
            let s = t.with_shape(Shape::Harmonic(Bank::lanczos(n)));
            let (o, st) = (loss(get(s, 0), get(t, 0)), loss(get(s, 1), get(t, 1)));
            eprintln!(
                "  | lancz N={n:2} | ramp {ramp:e} | {o:+.4} -> {st:+.4} (Δ {:+.4}) |",
                st - o
            );
        }
    }

    // #105 remaining 6 ramps of S2LAL flat-top sine
    let b_s2 = Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::S2lal);
    let rem_ramps: Vec<f64> = S2_RAMPS
        .iter()
        .copied()
        .filter(|r| !matches!(*r, 100e-12 | 1e-9 | 5e-9))
        .collect();
    let mut s2_jobs = Vec::new();
    for &ramp in &rem_ramps {
        let t = Timing::new(0.7, ramp);
        for a in [0, 1] {
            s2_jobs.push((Cell::Buffer, t, a));
            s2_jobs.push((Cell::Buffer, t.with_shape(Shape::FlatTopSine), a));
        }
    }
    let s2_res = run_steady(&b_s2, CALLERS_STORE, &s2_jobs, 2);
    eprintln!(
        "### #105 remaining 6 ramps (S2LAL buffer LVT 0.70 V, tick/3200, aJ: old -> steady):"
    );
    for (i, &ramp) in rem_ramps.iter().enumerate() {
        let (to, so, ts, ss) = (
            &s2_res[4 * i],
            &s2_res[4 * i + 1],
            &s2_res[4 * i + 2],
            &s2_res[4 * i + 3],
        );
        eprintln!(
            "  | ramp {ramp:e} | sine {:.4} -> {:.4} (Δ {:+.4}) | trap {:.4} -> {:.4} |",
            so.per_op() * 1e18,
            ss.per_op() * 1e18,
            (ss.per_op() - so.per_op()) * 1e18,
            to.per_op() * 1e18,
            ts.per_op() * 1e18,
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_clampgen_track_and_picks_table() {
    std::fs::create_dir_all(PICKS_STORE).unwrap();
    let mut cache = Cache::open(Some(Path::new(PICKS_STORE).join("bench.tsv"))).unwrap();
    let tools = asap7::tools_dir();
    let b = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let (pair, cap) = (&b.setup.pair, b.setup.gate_cap);
    let card = model_text(b.tools()).unwrap();
    let fnv = |x: &str| {
        x.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| {
            (h ^ u64::from(c)).wrapping_mul(0x100_0000_01b3)
        })
    };
    let c_gates = clampgen::clamp_gates(pair);
    let load = (SHARE * c_gates) as f64 * cap;
    eprintln!(
        "### #274 lal2_clampgen track & per_gate at SRAM picks (TT 25 °C, window [T, 5T], step tmax=1/{:.0} ramp):",
        recant_spice::s2lal_bench::STEPS_PER_RAMP
    );
    for (label, vdd, ramp) in [
        ("10 MHz 0.70 V", 0.70, 10e-9),
        ("1 MHz 0.60 V", 0.60, 100e-9),
        ("1 MHz 0.65 V", 0.65, 100e-9),
    ] {
        let t = Timing::new(vdd, ramp);
        for fins in FINS {
            let dk = clampgen::deck(&pair.with_nfin(fins), &t, load, 1 + clampgen::HOLD);
            let ck = format!(
                "goal3 clampgen SRAM 25 C {vdd} {ramp:e} {fins}-fin share {SHARE} step {:.0} {:016x} {:016x}",
                recant_spice::s2lal_bench::STEPS_PER_RAMP,
                fnv(&dk),
                fnv(&card)
            );
            let vals = cache
                .numbers(&ck, || {
                    let g = clampgen::run(b.tools(), pair, 25.0, cap, &t, fins, SHARE)?;
                    Ok(vec![g.per_cycle(), g.per_gate(), g.track])
                })
                .unwrap();
            eprintln!(
                "  | {label} | {fins}-fin | gen {:.4} aJ | helper/gate {:.4} aJ | track {:.2}% |",
                vals[0] * 1e18,
                vals[1] * 1e18,
                100.0 * vals[2],
            );
        }
    }

    // 4-cell steady table (TT 25 °C, AFTER=1): Plain N=9, Lanczos N=9, Trapezoid at tick/3200
    // (plus tick/400 bridge for CSwap where Trapezoid hits Timestep too small at tick/3200).
    let plain = Shape::Harmonic(sp::bank());
    let lancz = Shape::Harmonic(Bank::lanczos(9));
    let pts = [
        ("10 MHz 0.70 V", 0.70, 10e-9),
        ("1 MHz 0.60 V", 0.60, 100e-9),
        ("1 MHz 0.65 V", 0.65, 100e-9),
    ];
    let check_m = |s: &Steady, tag: &str| {
        assert!(s.conserved(1e-6), "{tag} not conserved");
        assert!(s.drift().unwrap() < 1e-4, "{tag} drift");
    };
    eprintln!("### #274 4-cell steady table (SRAM TT 25 °C, tick/3200, AFTER=1, metered, aJ/op):");
    for &(label, vdd, ramp) in &pts {
        eprintln!("  -- {label} --");
        for &cell in &DATAPATH_CELLS {
            let tp = Timing::new(vdd, ramp).with_shape(plain);
            let tl = Timing::new(vdd, ramp).with_shape(lancz);
            let tt = Timing::new(vdd, ramp).with_shape(Shape::Trapezoid);
            let sp_res = cell_steady::measure_after(
                &b,
                (cell, true),
                PICKS_STORE.as_ref(),
                (&tp, &tp),
                (FINE, 1),
            )
            .unwrap();
            let sl_res = cell_steady::measure_after(
                &b,
                (cell, true),
                PICKS_STORE.as_ref(),
                (&tl, &tl),
                (FINE, 1),
            )
            .unwrap();
            check_m(&sp_res, &format!("{label} {cell:?} plain"));
            check_m(&sl_res, &format!("{label} {cell:?} lancz"));
            match cell_steady::measure_after(
                &b,
                (cell, true),
                PICKS_STORE.as_ref(),
                (&tt, &tt),
                (FINE, 1),
            ) {
                Ok(st) => {
                    check_m(&st, &format!("{label} {cell:?} trap"));
                    eprintln!(
                        "    | {:8} | trap {:.4} | plain {:.4} ({:+.4}) | lancz {:.4} ({:+.4}) | D {:.4} |",
                        cell.name(),
                        st.per_op() * 1e18,
                        sp_res.per_op() * 1e18,
                        (sp_res.per_op() - st.per_op()) * 1e18,
                        sl_res.per_op() * 1e18,
                        (sl_res.per_op() - st.per_op()) * 1e18,
                        st.delivered() * 1e18,
                    );
                }
                Err(e) => {
                    assert!(
                        cell == Cell::Cswap && e.contains("Timestep too small"),
                        "{label} {cell:?}: {e}"
                    );
                    let c400 = Step::trap(400);
                    let t400 = cell_steady::measure_after(
                        &b,
                        (cell, true),
                        PICKS_STORE.as_ref(),
                        (&tt, &tt),
                        (c400, 1),
                    );
                    let p400 = cell_steady::measure_after(
                        &b,
                        (cell, true),
                        PICKS_STORE.as_ref(),
                        (&tp, &tp),
                        (c400, 1),
                    )
                    .unwrap();
                    let l400 = cell_steady::measure_after(
                        &b,
                        (cell, true),
                        PICKS_STORE.as_ref(),
                        (&tl, &tl),
                        (c400, 1),
                    )
                    .unwrap();
                    check_m(&p400, &format!("{label} cswap 400 plain"));
                    check_m(&l400, &format!("{label} cswap 400 lancz"));
                    eprintln!(
                        "    | {:8} | trap3200=Err(tts) | plain3200 {:.4} | lancz3200 {:.4} | tick/400: trap {:?} plain {:.4} lancz {:.4} |",
                        cell.name(),
                        sp_res.per_op() * 1e18,
                        sl_res.per_op() * 1e18,
                        t400.as_ref()
                            .map(|x| {
                                check_m(x, "cswap 400 trap");
                                x.per_op() * 1e18
                            })
                            .map_err(|_| "Err"),
                        p400.per_op() * 1e18,
                        l400.per_op() * 1e18,
                    );
                }
            }
        }
    }
}

#[test]
fn steady_callers_rest_decks_are_periodic() {
    use recant_spice::devices::{Device, Pair};
    use recant_spice::s2lal_bench::Setup;
    use recant_spice::s2lal_load::Fanout;

    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let setup = Setup {
        pair: Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        },
        temp: 25.0,
        gate_cap: 1e-16,
        fanout: Fanout::Buffer,
        family: Family::Lal2,
    };
    for &n in &LANCZOS_ORDERS {
        let t = Timing::new(VDD, 10e-9).with_shape(Shape::Harmonic(Bank::lanczos(n)));
        let dk = cell_steady::deck(&setup, (CELL, true), (&t, &t), FINE);
        assert!(cell_steady::periodic(&dk, &t, &t).is_empty(), "lancz N={n}");
    }
    let s2 = Setup {
        family: Family::S2lal,
        pair: setup.pair.clone(),
        ..setup
    };
    let ft = Timing::new(0.70, 50e-9).with_shape(Shape::FlatTopSine);
    let dk = cell_steady::deck(&s2, (Cell::Buffer, true), (&ft, &ft), FINE);
    assert!(
        cell_steady::periodic(&dk, &ft, &ft).is_empty(),
        "FlatTopSine"
    );
    let sp_t = Timing::new(0.60, 100e-9).with_shape(Shape::Harmonic(sp::bank()));
    for &c in &DATAPATH_CELLS {
        let dc = cell_steady::deck_after(&setup, (c, true), (&sp_t, &sp_t), (FINE, 1));
        assert!(cell_steady::periodic(&dc, &sp_t, &sp_t).is_empty(), "{c:?}");
    }
}
