//! The harmonic margins and the even budget on the picks' own device
//! (issue #506, item 1; src/bank_margins.rs): #383's method
//! (`tests/bank_margin.rs`, `tests/bank_even.rs::the_joint_margin_budget`)
//! on [`vf::bench`]'s calibrated `SRAM` device with the block's kept card,
//! at `SRAM 0.70 V` on the `10 MHz` ramp and `SRAM 0.60 V` on the `1 MHz`
//! ramp, beside #383's `LVT 0.70 V` bench (stored runs). Run with
//! `cargo test --release -p recant-spice --test bank_margin_sram -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_card_key::{KEPT, model_text};
use recant_spice::bank_margin::{self as bm, Error, Point, RAMPS};
use recant_spice::bank_margins::{self as ms, Curves, Set};
use recant_spice::lal2::Family;
use recant_spice::lal2_chain_jobs::fingerprint;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self as vf, Cond};

/// The cell bench's store (shared with tests/bank_margin.rs).
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
/// The co-simulation store (its `bench.tsv` holds the device fit).
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
/// ngspice runs at once.
const WORKERS: usize = 2;

/// The picks: label, supply, ramp.
const PICKS: [(&str, f64, f64); 2] = [
    ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0]),
    ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1]),
];

/// #383's joint cases and 2 smaller equal shares (issue #506, declared
/// before the runs): (phase share, amplitude share).
const CASES: [(f64, f64); 9] = [
    (0.5, 0.0),
    (1.0, 0.0),
    (0.17, 0.0),
    (0.0, 0.27),
    (0.17, 0.27),
    (0.15, 0.15),
    (0.2, 0.2),
    (0.05, 0.05),
    (0.1, 0.1),
];

/// The pick's own `SRAM` bench: its card is the block's (asserted).
fn sram_bench() -> Bench {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    std::fs::create_dir_all(COSIM).unwrap();
    let b = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let card = model_text(b.tools()).unwrap();
    assert_eq!(
        fingerprint(&card),
        KEPT[0].1,
        "the bench's card is the block's"
    );
    b
}

/// #269's bench (`LVT 0.70 V`, stored runs).
fn lvt_bench() -> Bench {
    Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::Lal2)
}

/// The runs `jobs` on bench `b`, [`WORKERS`] at once.
fn run(b: &Bench, on: (Flavor, f64), jobs: &[(f64, Option<Error>)]) -> Vec<Point> {
    jobs.chunks(WORKERS)
        .flat_map(|ch| bm::measure_on(b, on, MARGIN.as_ref(), ch).unwrap())
        .collect()
}

/// The cost (the 3rd's `+2°` rise) and the curves at `ramp`.
fn curves(pts: &[Point], ramp: f64) -> (f64, Curves) {
    (
        ms::rise_of(pts, ramp, Error::Phase(3, 2.0)).unwrap(),
        ms::curves(pts, ramp).expect("every run"),
    )
}

/// The cost and the margin set at `ramp`, the curves printed.
fn derived(pts: &[Point], ramp: f64) -> (f64, Set) {
    let (cost, cs) = curves(pts, ramp);
    for (k, c) in bm::HARMONICS.iter().zip(&cs) {
        let pts = |c: &[(f64, f64)]| {
            c.iter()
                .map(|(e, x)| format!("{e}: {:+.4}", 100.0 * x))
                .collect::<Vec<_>>()
                .join(", ")
        };
        eprintln!(
            "    k={k}: rise (pt of D) phase + {{{}}}, − {{{}}}; amplitude + {{{}}}, − {{{}}}",
            pts(&c[0]),
            pts(&c[1]),
            pts(&c[2]),
            pts(&c[3])
        );
        eprintln!(
            "    k={k}: margins + / − phase {:.2}° / {:.2}°, amplitude {:.2} % / {:.2} %",
            ms::side(&c[0], cost),
            ms::side(&c[1], cost),
            ms::side(&c[2], cost),
            ms::side(&c[3], cost)
        );
    }
    (cost, ms::set_at(&cs, cost))
}

/// The resolution probe (declared before its runs): the even set at
/// `×0.01 .. ×0.05`, whose true rise is about 0.
fn tiny() -> [Error; 5] {
    TINY_SCALES.map(|s| Error::Even(bm::EVEN.scale(s)))
}

/// The resolution probe's scales.
const TINY_SCALES: [f64; 5] = [0.01, 0.02, 0.03, 0.04, 0.05];

/// #506's set of the pick at `vdd` on the old window (issue #517: the
/// end-effect figures; the code's sets are the steady ones).
fn end_effect(vdd: f64) -> &'static ms::Device {
    ms::END_EFFECT
        .iter()
        .find(|d| (d.vdd - vdd).abs() < 1e-3)
        .expect("an end-effect set")
}

fn show(s: &Set) -> String {
    s.iter()
        .map(|(k, p, a)| format!("{k}: {p:.1}° / {:.1} %", 100.0 * a))
        .collect::<Vec<_>>()
        .join(", ")
}

fn plain(ramp: f64) -> Vec<(f64, Option<Error>)> {
    vec![(ramp, None), (ramp, Some(Error::None))]
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_margins_on_the_picks_own_device() {
    let all = |ramp: f64| -> Vec<(f64, Option<Error>)> {
        let mut j = vec![(ramp, None)];
        j.extend(Error::all().into_iter().map(|e| (ramp, Some(e))));
        j
    };
    let sram_all = |ramp: f64| {
        let mut j = all(ramp);
        j.extend(tiny().map(|e| (ramp, Some(e))));
        j
    };
    // #383's bench, both ramps (stored)
    let lvt_jobs: Vec<_> = RAMPS.iter().flat_map(|&r| all(r)).collect();
    let lvt = run(&lvt_bench(), (FLAVOR, VDD), &lvt_jobs);
    let mut lvt_sets = Vec::new();
    for ramp in RAMPS {
        eprintln!("### LVT 0.70 V, ramp {ramp:e} s");
        let (cost, set) = derived(&lvt, ramp);
        eprintln!("  cost {cost:.5} of D; margins {}", show(&set));
        lvt_sets.push(set);
    }
    let lvt_set = ms::smaller(&lvt_sets[0], &lvt_sets[1]);
    eprintln!(
        "### LVT 0.70 V, the smaller of the ramps: {}",
        show(&lvt_set)
    );
    eprintln!(
        "### DERIVED (old window, END_EFFECT): {}",
        show(&bm::END_EFFECT)
    );
    // the rule gives DERIVED within 0.1, but for the 3rd's amplitude
    // (#18's 2 % by #383's choice)
    for (n, (got, want)) in lvt_set.iter().zip(bm::END_EFFECT).enumerate() {
        assert!((got.1 - want.1).abs() <= 0.1 + 1e-9, "{got:?} {want:?}");
        if n > 0 {
            assert!((got.2 - want.2).abs() <= 1e-3 + 1e-9, "{got:?} {want:?}");
        }
    }
    // the picks' own device
    let b = sram_bench();
    for (label, vdd, ramp) in PICKS {
        let pts = run(&b, (Flavor::Sram, vdd), &sram_all(ramp));
        assert!(pts.iter().take(2).all(|p| p.outcome.functional()));
        eprintln!("### {label} (SRAM device, card {:016x})", KEPT[0].1);
        let (cost, set) = derived(&pts, ramp);
        let n = pts
            .iter()
            .filter(|p| !p.outcome.functional())
            .map(|p| format!("{:?}", p.error))
            .collect::<Vec<_>>();
        let probe = tiny().map(|e| ms::rise_of(&pts, ramp, e).unwrap());
        eprintln!(
            "  the resolution probe, EVEN ×0.01 .. ×0.05: rise {:?} of D",
            probe.map(|x| format!("{x:+.6}"))
        );
        let declared = probe.iter().map(|x| x.abs()).fold(0.0, f64::max);
        let res = ms::fit_residual(&TINY_SCALES, &probe);
        eprintln!(
            "  resolution: the rule as written (largest |rise|) {declared:.6} of D, cost / it {:.1}; the probe's residual from its line through 0 {res:.2e} of D (choice after the runs)",
            cost / declared
        );
        let cs = curves(&pts, ramp).1;
        let (lo, hi) = (ms::set_at(&cs, cost - res), ms::set_at(&cs, cost + res));
        eprintln!(
            "  cost {cost:.5} of D; resolution {res:.6} of D (cost / resolution {:.1}); margins {}; not functional: {n:?}",
            cost / res,
            show(&set)
        );
        eprintln!("  margins at cost − resolution: {}", show(&lo));
        eprintln!("  margins at cost + resolution: {}", show(&hi));
        let d = end_effect(vdd);
        for (got, want) in set.iter().zip(d.set) {
            assert!(
                got.0 == want.0 && (got.1 - want.1).abs() < 1e-9 && (got.2 - want.2).abs() < 1e-9,
                "{label}: {got:?} {want:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_joint_and_even_budgets_on_the_picks_own_device() {
    let pats = |x: f64| if x == 0.0 { 1u8 } else { 16 };
    let jobs = |ramp: f64, set: Set, cases: &[(f64, f64)]| {
        let mut j = plain(ramp);
        j.push((ramp, Some(Error::Phase(3, 2.0))));
        for &(p, a) in cases {
            for pf in 0..pats(p) {
                for af in 0..pats(a) {
                    let e = Error::Joint {
                        set,
                        phase: p,
                        amp: a,
                        pflip: pf,
                        aflip: af,
                    };
                    j.push((ramp, Some(e)));
                }
            }
        }
        j
    };
    // the worst pattern of each case, × the 2° cost
    let worst = |pts: &[Point], ramp: f64, set: Set, cases: &[(f64, f64)]| -> Vec<f64> {
        let cost = ms::rise_of(pts, ramp, Error::Phase(3, 2.0)).unwrap();
        cases
            .iter()
            .map(|&(p, a)| {
                let mut w = f64::MIN;
                for pf in 0..pats(p) {
                    for af in 0..pats(a) {
                        let e = Error::Joint {
                            set,
                            phase: p,
                            amp: a,
                            pflip: pf,
                            aflip: af,
                        };
                        w = w.max(ms::rise_of(pts, ramp, e).unwrap() / cost);
                    }
                }
                w
            })
            .collect()
    };
    let budget = |cases: &[(f64, f64)], w: &[f64]| {
        let eq: Vec<(f64, f64)> = cases
            .iter()
            .zip(w)
            .filter(|(c, _)| c.0 == c.1)
            .map(|(c, w)| (c.0, *w))
            .collect();
        ms::joint_share(&eq)
    };
    let table = |label: &str, cases: &[(f64, f64)], w: &[f64]| {
        eprintln!("### {label}: worst pattern × the 2° cost");
        for (c, w) in cases.iter().zip(w) {
            eprintln!("    phase {} / amplitude {}: {w:.3}×", c.0, c.1);
        }
    };
    // #383's bench, its 7 cases (stored): a share holds if it holds at
    // both ramps; its worst is the larger
    let lvt = lvt_bench();
    let mut both = vec![f64::MIN; 7];
    for ramp in RAMPS {
        let pts = run(
            &lvt,
            (FLAVOR, VDD),
            &jobs(ramp, bm::END_EFFECT, &CASES[..7]),
        );
        let w = worst(&pts, ramp, bm::END_EFFECT, &CASES[..7]);
        table(&format!("LVT 0.70 V, ramp {ramp:e} s"), &CASES[..7], &w);
        let j = budget(&CASES[..7], &w).unwrap();
        eprintln!(
            "  this ramp alone: joint share {}, worst {:.3}×, even budget {:.3}×",
            j.0,
            j.1,
            1.0 - j.1
        );
        both.iter_mut().zip(&w).for_each(|(b, x)| *b = b.max(*x));
    }
    let j = budget(&CASES[..7], &both).unwrap();
    eprintln!(
        "### LVT 0.70 V, both ramps (#383): joint share {}, worst {:.3}×, even budget {:.3}×",
        j.0,
        j.1,
        1.0 - j.1
    );
    let old = &recant_spice::steady_lvt::END_EFFECT_LVT;
    assert_eq!(j.0, old.joint);
    assert!((j.1 - old.worst).abs() < 5e-3, "{j:?}");
    // the picks' own device, each on its own margins
    let b = sram_bench();
    for (label, vdd, ramp) in PICKS {
        let set = end_effect(vdd).set;
        let pts = run(&b, (Flavor::Sram, vdd), &jobs(ramp, set, &CASES));
        let w = worst(&pts, ramp, set, &CASES);
        table(label, &CASES, &w);
        let j = budget(&CASES, &w);
        eprintln!(
            "  joint share {:?}, even budget {:?}",
            j.map(|j| (j.0, j.1)),
            j.map(|j| 1.0 - j.1)
        );
        let d = end_effect(vdd);
        let j = j.expect("a joint share holds");
        assert_eq!(j.0, d.joint, "{label}");
        assert!((j.1 - d.worst).abs() < 5e-3, "{label}: {j:?}");
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_absolute_reading_and_the_energy_lowering_errors() {
    // reading (c) (issue #506's review; run notes, before these runs): the
    // cost anchored to #269's LVT 2° rise at the same ramp
    let lvt = run(
        &lvt_bench(),
        (FLAVOR, VDD),
        &RAMPS
            .iter()
            .flat_map(|&r| {
                [
                    (r, None),
                    (r, Some(Error::None)),
                    (r, Some(Error::Phase(3, 2.0))),
                ]
            })
            .collect::<Vec<_>>(),
    );
    let b = sram_bench();
    let joint = |set: Set, pf: u8, af: u8| Error::Joint {
        set,
        phase: 0.15,
        amp: 0.15,
        pflip: pf,
        aflip: af,
    };
    // the 4 single errors that lower the energy at 10 MHz, at once
    let low: Set = [
        (3, 0.0, 0.05),
        (5, 5.0, 0.0),
        (7, 20.0, 0.0),
        (9, 0.0, 0.50),
    ];
    let combo = Error::Joint {
        set: low,
        phase: 1.0,
        amp: 1.0,
        pflip: 0b0010,
        aflip: 0,
    };
    let cb = combo.bank();
    assert_eq!(
        (cb.phase_deg[1], cb.phase_deg[2], cb.phase_deg[3]),
        (0.0, -5.0, 20.0)
    );
    assert_eq!((cb.amp_pct[1], cb.amp_pct[4]), (5.0, 50.0));
    let mut fails = Vec::new();
    for (i, (label, vdd, ramp)) in PICKS.iter().enumerate() {
        let anchor = ms::rise_of(&lvt, *ramp, Error::Phase(3, 2.0)).unwrap();
        let mut jobs = vec![(*ramp, None)];
        jobs.extend(Error::all().into_iter().map(|e| (*ramp, Some(e))));
        let pts0 = run(&b, (Flavor::Sram, *vdd), &jobs);
        let (cost, cs) = curves(&pts0, *ramp);
        let set = ms::set_at(&cs, anchor);
        eprintln!(
            "### {label}, reading (c): anchor {anchor:.5} of D (the device's own 2° cost {cost:.5}); margins {}",
            show(&set)
        );
        let d = &recant_spice::steady_margins::END_EFFECT_C[i];
        if set
            .iter()
            .zip(d.set)
            .any(|(g, w)| g.0 != w.0 || (g.1 - w.1).abs() > 1e-9 || (g.2 - w.2).abs() > 1e-9)
        {
            fails.push(format!("{label}: the (c) set {set:?}"));
        }
        let mut jobs: Vec<_> = (0..16u8)
            .flat_map(|pf| (0..16u8).map(move |af| (pf, af)))
            .map(|(pf, af)| (*ramp, Some(joint(set, pf, af))))
            .collect();
        jobs.extend(plain(*ramp));
        if i == 0 {
            jobs.push((*ramp, Some(combo)));
        }
        let pts = run(&b, (Flavor::Sram, *vdd), &jobs);
        let worst = (0..16u8)
            .flat_map(|pf| (0..16u8).map(move |af| (pf, af)))
            .map(|(pf, af)| ms::rise_of(&pts, *ramp, joint(set, pf, af)).unwrap())
            .fold(f64::MIN, f64::max);
        eprintln!(
            "  joint 0.15 of the (c) margins: worst {:.5} of D = {:.3}× the anchor; even budget (c) {:.3}× the anchor",
            worst,
            worst / anchor,
            1.0 - worst / anchor
        );
        if (worst / anchor - d.worst).abs() >= 5e-4
            || d.joint != 0.15
            || (d.even + d.worst - 1.0).abs() > 1e-12
        {
            fails.push(format!("{label}: the (c) worst {}", worst / anchor));
        }
        if i == 0 {
            let singles = [
                Error::Phase(7, 20.0),
                Error::Amp(3, 5.0),
                Error::Phase(5, -5.0),
                Error::Amp(9, 50.0),
            ];
            let sum: f64 = singles
                .iter()
                .map(|&e| ms::rise_of(&pts0, *ramp, e).unwrap())
                .sum();
            let both = ms::rise_of(&pts, *ramp, combo).unwrap();
            eprintln!(
                "  the 4 energy-lowering errors: singles sum {:+.4} pt, at once {:+.4} pt (ratio {:.3})",
                100.0 * sum,
                100.0 * both,
                both / sum
            );
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
