//! The harmonic margins, the joint share and the even budget on steady
//! cycles (issue #517, item 3; `src/steady_margins.rs`, run notes R1, R3–R5):
//! #383's rule as coded on the steady window at `tick/3200` (the joint
//! patterns screened at `tick/400`, R1 (ii)) on the picks' own `SRAM`
//! device (`vf::bench`, the block's kept card): `SRAM 0.70 V` at `10 MHz`,
//! `SRAM 0.60 V` at `1 MHz`; on #269's `LVT 0.70 V` bench only its `2°`
//! rise (reading (d)'s anchor; `bank_margin::DERIVED` is not re-derived).
//! Run with
//! `cargo test --release -p recant-spice --test steady_margins -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank_margin::{self as bm, Error, Point, RAMPS};
use recant_spice::bank_margins::{self as ms, Set};
use recant_spice::bank_step::{Step, pick_bench};
use recant_spice::cell_steady::Steady;
use recant_spice::lal2::Family;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_sweep::Bench;
use recant_spice::steady_lvt as sl;
use recant_spice::steady_margins::{self as sm, points};
use std::path::Path;

/// The store of the steady margin runs.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
/// The co-simulation store (its `bench.tsv` holds the device fit).
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The derived step and the record step (R1).
const FINE: Step = Step::trap(3200);
const CODE: Step = Step::trap(400);

/// The picks: label, supply, ramp.
const PICKS: [(&str, f64, f64); 2] = [
    ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0]),
    ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1]),
];

/// #506's resolution probe's scales.
const TINY: [f64; 5] = [0.01, 0.02, 0.03, 0.04, 0.05];

fn lvt() -> Bench {
    Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::Lal2)
}

fn sram() -> Bench {
    pick_bench(&asap7::tools_dir(), Path::new(COSIM)).unwrap()
}

fn all(ramp: f64, tiny: bool) -> Vec<(f64, Option<Error>)> {
    let mut j = vec![(ramp, None)];
    j.extend(Error::all().into_iter().map(|e| (ramp, Some(e))));
    if tiny {
        j.extend(TINY.map(|s| (ramp, Some(Error::Even(bm::EVEN.scale(s))))));
    }
    j
}

/// Metered steady runs, every one conserving and settled (asserted).
fn run(b: &Bench, vdd: f64, jobs: &[(f64, Option<Error>)], step: Step) -> Vec<(Point, Steady)> {
    let r = sm::measure(b, (vdd, true), Path::new(STORE), jobs, step).unwrap();
    let mut worst = 0.0f64;
    for (p, s) in &r {
        assert!(s.conserved(1e-6), "{:?}: not conserved", p.error);
        let d = s.drift().unwrap();
        assert!(d < 1e-4, "{:?}: drift {d:e} of D", p.error);
        worst = worst.max(d);
    }
    eprintln!(
        "  {} runs: conserved within 1e-6; largest drift (cycle 3 against 1) {worst:.2e} of D",
        r.len()
    );
    r
}

/// Two sets equal within `1e-9` (a derived margin is `round1(x) / 100`).
fn same(a: &Set, b: &Set) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| x.0 == y.0 && (x.1 - y.1).abs() < 1e-9 && (x.2 - y.2).abs() < 1e-9)
}

fn show(s: &Set) -> String {
    s.iter()
        .map(|(k, p, a)| format!("{k}: {p:.1}° / {:.1} %", 100.0 * a))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The cost and the set at `ramp`, the curves printed.
fn derive(pts: &[Point], ramp: f64, cost: Option<f64>) -> (f64, Set) {
    let own = ms::rise_of(pts, ramp, Error::Phase(3, 2.0)).unwrap();
    let cost = cost.unwrap_or(own);
    let cs = ms::curves(pts, ramp).expect("every run");
    for (k, c) in bm::HARMONICS.iter().zip(&cs) {
        let f = |c: &[(f64, f64)]| {
            c.iter()
                .map(|(e, x)| format!("{e}: {:+.4}", 100.0 * x))
                .collect::<Vec<_>>()
                .join(", ")
        };
        eprintln!(
            "    k={k}: rise (pt of D) phase + {{{}}}, − {{{}}}; amplitude + {{{}}}, − {{{}}}",
            f(&c[0]),
            f(&c[1]),
            f(&c[2]),
            f(&c[3])
        );
    }
    (cost, ms::set_at(&cs, cost))
}

/// R4: per harmonic and kind, the rises at the smallest error of both
/// signs, the even and odd parts, and whether both exceed `res`.
fn premise(pts: &[Point], ramp: f64, res: f64) -> Vec<(usize, &'static str, f64, f64, bool)> {
    let mut v = Vec::new();
    for k in bm::HARMONICS {
        for (kind, up, down) in [
            ("phase", Error::Phase(k, 2.0), Error::Phase(k, -2.0)),
            ("amplitude", Error::Amp(k, 2.0), Error::Amp(k, -2.0)),
        ] {
            let (a, b) = (
                ms::rise_of(pts, ramp, up).unwrap(),
                ms::rise_of(pts, ramp, down).unwrap(),
            );
            v.push((k, kind, a, b, a > res && b > res));
        }
    }
    v
}

/// The `LVT` `2°` rise at each ramp (reading (d)'s anchor), steady, `step`.
fn lvt_anchor(step: Step) -> [f64; 2] {
    let jobs: Vec<_> = RAMPS
        .iter()
        .flat_map(|&r| {
            [
                (r, None),
                (r, Some(Error::None)),
                (r, Some(Error::Phase(3, 2.0))),
            ]
        })
        .collect();
    let pts = points(&run(&lvt(), VDD, &jobs, step));
    RAMPS.map(|r| ms::rise_of(&pts, r, Error::Phase(3, 2.0)).unwrap())
}

/// The pick's own-unit set and cost, and its points, from the stored
/// `tick/3200` runs (`the_margins_on_steady_cycles`).
fn sram_set(b: &Bench, vdd: f64, ramp: f64) -> (f64, Set, Vec<Point>, f64) {
    let pts = points(&run(b, vdd, &all(ramp, true), FINE));
    let probe = TINY.map(|s| ms::rise_of(&pts, ramp, Error::Even(bm::EVEN.scale(s))).unwrap());
    let res = ms::fit_residual(&TINY, &probe);
    let cost = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
    let cs = ms::curves(&pts, ramp).expect("every run");
    (cost, ms::set_at(&cs, cost), pts, res)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_margins_on_steady_cycles() {
    let anchor = lvt_anchor(FINE);
    eprintln!(
        "LVT 0.70 V steady 2° rise (tick/3200): {:.4} / {:.4} pt (merged old window {:.4} / {:.4})",
        100.0 * anchor[0],
        100.0 * anchor[1],
        100.0 * 0.012746,
        100.0 * 0.050354
    );
    let b = sram();
    for (i, (label, vdd, ramp)) in PICKS.into_iter().enumerate() {
        let (cost, set, pts, res) = sram_set(&b, vdd, ramp);
        eprintln!("### {label} (SRAM device, tick/3200)");
        let _ = derive(&pts, ramp, None);
        eprintln!(
            "  2° cost {:.4} pt of D; resolution {:.2e} of D (cost / resolution {:.0})",
            100.0 * cost,
            res,
            cost / res
        );
        eprintln!(
            "  own-unit margins {} (merged {})",
            show(&set),
            show(&ms::of(Flavor::Sram, vdd).unwrap().set)
        );
        let mut minima = 0;
        for (k, kind, a, b, ok) in premise(&pts, ramp, res) {
            minima += usize::from(ok);
            eprintln!(
                "    premise k={k} {kind}: +2 {:+.4} / −2 {:+.4} pt, even {:+.4}, odd {:+.4}: {}",
                100.0 * a,
                100.0 * b,
                50.0 * (a + b),
                50.0 * (a - b),
                if ok { "minimum" } else { "NOT a minimum" }
            );
        }
        eprintln!("  premise holds on {minima} of 8 axes");
        let a = ms::ABSOLUTE_SHARE * anchor[i];
        let cs = ms::curves(&pts, ramp).unwrap();
        let dset = ms::set_at(&cs, a);
        eprintln!(
            "  reading (d): A = {} × LVT steady 2° rise = {:.4} pt; set {} (end effect {})",
            ms::ABSOLUTE_SHARE,
            100.0 * a,
            show(&dset),
            show(&ms::END_EFFECT_D[i].set)
        );
        // the pinned figures (src/steady_margins.rs, src/bank_margins.rs)
        let mut fails = Vec::new();
        let near = |x: f64, want: f64| (100.0 * x - want).abs() <= 6e-5;
        for (j, (k, kind, a, b, ok)) in premise(&pts, ramp, res).into_iter().enumerate() {
            if !near(a, sm::PREMISE[i][j][0])
                || !near(b, sm::PREMISE[i][j][1])
                || ok != sm::minimum(i, j)
            {
                fails.push(format!(
                    "premise k={k} {kind}: {:+.6} / {:+.6} pt",
                    100.0 * a,
                    100.0 * b
                ));
            }
        }
        if !near(cost, sm::COST[i])
            || !near(anchor[i], sm::LVT_ANCHOR[i])
            || (res / sm::RESOLUTION[i] - 1.0).abs() > 0.01
        {
            fails.push(format!(
                "cost {cost:e}, anchor {:e}, resolution {res:e}",
                anchor[i]
            ));
        }
        let (own, d) = (ms::of(Flavor::Sram, vdd).unwrap(), &ms::READING_D[i]);
        if !same(&set, &own.set) || !same(&dset, &d.set) {
            fails.push(format!("sets {set:?} {dset:?}"));
        }
        assert!(fails.is_empty(), "{label}: {}", fails.join("; "));
    }
}

/// The equal-share joint error of `set` at share `x` with sign patterns
/// `pf`, `af`.
fn joint(set: Set, x: f64, pf: u8, af: u8) -> Error {
    Error::Joint {
        set,
        phase: x,
        amp: x,
        pflip: pf,
        aflip: af,
    }
}

/// R1 (ii): every pattern of share `x` at `tick/400` (unmetered), the 3
/// worst again at `tick/3200`: (worst at `tick/400` × its cost, worst at
/// `tick/3200` × its cost, the worst pattern).
fn joint_worst(
    b: &Bench,
    vdd: f64,
    ramp: f64,
    set: Set,
    x: f64,
    fine_cost: f64,
) -> (f64, f64, (u8, u8)) {
    let pats: Vec<(u8, u8)> = (0..16u8)
        .flat_map(|p| (0..16u8).map(move |a| (p, a)))
        .collect();
    let mut jobs = vec![
        (ramp, None),
        (ramp, Some(Error::None)),
        (ramp, Some(Error::Phase(3, 2.0))),
    ];
    jobs.extend(pats.iter().map(|&(p, a)| (ramp, Some(joint(set, x, p, a)))));
    let r = sm::measure(b, (vdd, false), Path::new(STORE), &jobs, CODE).unwrap();
    let pts = points(&r);
    let cost = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
    let mut by: Vec<(f64, (u8, u8))> = pats
        .iter()
        .map(|&(p, a)| {
            (
                ms::rise_of(&pts, ramp, joint(set, x, p, a)).unwrap() / cost,
                (p, a),
            )
        })
        .collect();
    by.sort_by(|a, b| b.0.total_cmp(&a.0));
    let top: Vec<_> = by
        .iter()
        .take(3)
        .map(|&(_, (p, a))| (ramp, Some(joint(set, x, p, a))))
        .collect();
    let mut fj = vec![(ramp, None), (ramp, Some(Error::None))];
    fj.extend(top.iter().copied());
    let fp = points(&run(b, vdd, &fj, FINE));
    let (w, at) = top
        .iter()
        .map(|&(_, e)| ms::rise_of(&fp, ramp, e.unwrap()).unwrap() / fine_cost)
        .zip(by.iter().map(|x| x.1))
        .fold(
            (f64::MIN, (0, 0)),
            |m, (w, at)| if w > m.0 { (w, at) } else { m },
        );
    (by[0].0, w, at)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_joint_and_even_budgets_on_steady_cycles() {
    let b = sram();
    let anchor = lvt_anchor(FINE);
    let mut fails = Vec::new();
    for (i, (label, vdd, ramp)) in PICKS.into_iter().enumerate() {
        let (cost, set, pts, _) = sram_set(&b, vdd, ramp);
        // reading (d): its set at A, its worst pattern at 0.15 in units of A
        let a = ms::ABSOLUTE_SHARE * anchor[i];
        let dcs = ms::curves(&pts, ramp).unwrap();
        let dset = ms::set_at(&dcs, a);
        eprintln!(
            "  reading (d) marks: {:?}",
            recant_spice::steady_lvt::marks(&dcs, a)
        );
        let (d400, dw, dat) = joint_worst(&b, vdd, ramp, dset, 0.15, a);
        eprintln!(
            "### {label}, reading (d): A {:.4} pt, set {}, 0.15 worst {dw:.3}× A at tick/3200 (pattern {dat:?}); {d400:.3}× the own cost at tick/400 (merged worst {:.3})",
            100.0 * a,
            show(&dset),
            ms::READING_D[i].worst
        );
        eprintln!(
            "### {label}: own-unit set {}, 2° cost {:.4} pt",
            show(&set),
            100.0 * cost
        );
        let mut cases = Vec::new();
        let mut x = 0.15;
        loop {
            let (w400, w, at) = joint_worst(&b, vdd, ramp, set, x, cost);
            eprintln!(
                "  share {x}: worst {w:.3}× at tick/3200 (pattern {at:?}); {w400:.3}× at tick/400"
            );
            cases.push((x, w));
            // #383's equal shares 0.05 .. 0.2 as a ladder from 0.15: up while
            // a share holds, down while it fails (R3 named #506's 9 cases;
            // only their equal shares set the joint share: a change of the
            // written rule, disclosed in the run notes of 02:50)
            let next = if w <= 1.0 {
                (x < 0.2 && !cases.iter().any(|c| c.0 > x)).then_some(0.2)
            } else {
                [0.1, 0.05].into_iter().find(|&y| y < x)
            };
            match next {
                Some(y) => x = y,
                None => break,
            }
        }
        let j = ms::joint_share(&cases);
        // issue #520: the ladder is the pinned one, and the rule as written
        // (no band) gives the recorded device
        let mut lad = cases.clone();
        lad.sort_by(|p, q| p.0.total_cmp(&q.0));
        // SRAM_LADDERS is (1 MHz, 10 MHz); PICKS is (10 MHz, 1 MHz)
        let pin = &sl::SRAM_LADDERS[1 - i][..lad.len()];
        if lad
            .iter()
            .zip(pin)
            .any(|(c, p)| c.0 != p.0 || (c.1 - p.1).abs() >= 5e-4)
        {
            fails.push(format!("{label}: ladder {lad:?}"));
        }
        let aw = sl::as_written(&cases).unwrap();
        let rec = if i == 1 {
            (sl::AS_WRITTEN[1].joint, sl::AS_WRITTEN[1].worst)
        } else {
            j.unwrap()
        };
        if aw.0 != rec.0 || (aw.1 - rec.1).abs() >= 5e-4 {
            fails.push(format!("{label}: as written {aw:?}"));
        }
        // reading (d) under the rule as written (A = 0.005 × the LVT rise):
        // the recorded sets and worsts, from round D's stored runs
        let a_aw = sl::AS_WRITTEN[0].even * anchor[i];
        let aw_set = ms::set_at(&dcs, a_aw);
        let (_, aw_w, _) = joint_worst(&b, vdd, ramp, aw_set, 0.15, a_aw);
        let rd = &sl::AS_WRITTEN_D[i];
        eprintln!(
            "  reading (d) as written: A {:.4} pt, set {}, 0.15 worst {aw_w:.3}× A",
            100.0 * a_aw,
            show(&aw_set)
        );
        if !same(&aw_set, &rd.set) || (aw_w - rd.worst).abs() >= 5e-4 {
            fails.push(format!("{label}: (d) as written {aw_set:?} {aw_w}"));
        }
        let own = ms::of(Flavor::Sram, vdd).unwrap();
        let held = j.is_some_and(|j| j.0 == own.joint && (j.1 - own.worst).abs() < 5e-4);
        let dd = &ms::READING_D[i];
        if !(held && same(&dset, &dd.set) && (dw - dd.worst).abs() < 5e-4) {
            fails.push(format!("{label}: {j:?}, (d) {dw}"));
        }
        // past the ladder's top (issue #517's review): where 0.2 holds (firm
        // or not, issue #520), one step more, bounding the share from above
        if cases.iter().any(|c| c.0 == 0.2 && c.1 <= 1.0) {
            let (w400, w, at) = joint_worst(&b, vdd, ramp, set, 0.25, cost);
            eprintln!(
                "  past the ladder, share 0.25: worst {w:.3}× at tick/3200 (pattern {at:?}); {w400:.3}× at tick/400"
            );
            assert!((w - sm::PAST_LADDER).abs() < 5e-4, "{w}");
        }
        eprintln!(
            "  joint share {:?}, even budget {:?} (merged {:?})",
            j.map(|j| (j.0, j.1)),
            j.map(|j| 1.0 - j.1),
            ms::of(Flavor::Sram, vdd).map(|d| (d.joint, d.worst, d.even))
        );
    }
    assert!(fails.is_empty(), "{}", fails.join("; "));
}
