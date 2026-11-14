//! Step 2 of issue #520: #383's `LVT` margins (`bank_margin::DERIVED`),
//! joint share and `0.34×` even budget on steady cycles, by #383's rule and
//! method (`src/steady_lvt.rs`, run notes R6–R10), on #269's bench
//! (`Bench::load(LVT)`, `LVT 0.70 V`) through the steady entry point
//! (`cell_steady`, `tick/3200`; the joint patterns screened at `tick/100`, the cut of the run notes),
//! beside the same rule on the stored old-window runs; then reading (d)
//! with both of its factors steady. Run with
//! `cargo test --release -p recant-spice --test steady_lvt -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank_margin::{self as bm, Error, Point, RAMPS};
use recant_spice::bank_margins::{self as ms, Set};
use recant_spice::bank_step::Step;
use recant_spice::cell_steady::Steady;
use recant_spice::lal2::Family;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_sweep::Bench;
use recant_spice::steady_lvt::{self as sl, Mark};
use recant_spice::steady_margins::{self as sm, points};
use std::path::Path;

/// The store of the steady runs (shared with tests/steady_margins.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
/// The old window's cell-bench store (#383's runs).
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

const FINE: Step = Step::trap(3200);
/// The screening step (the cut of 2026-11-14 in the run notes).
const SCREEN: Step = Step::trap(100);
/// The screen's patterns run again at [`FINE`].
const TOP: usize = 4;

/// #506's resolution probe's scales.
const TINY: [f64; 5] = [0.01, 0.02, 0.03, 0.04, 0.05];

fn lvt() -> Bench {
    Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::Lal2)
}

fn all(ramp: f64, tiny: bool) -> Vec<(f64, Option<Error>)> {
    let mut j = vec![(ramp, None)];
    j.extend(Error::all().into_iter().map(|e| (ramp, Some(e))));
    if tiny {
        j.extend(TINY.map(|s| (ramp, Some(Error::Even(bm::EVEN.scale(s))))));
    }
    j
}

/// Metered steady runs on `b` at `vdd`, every one conserving and settled.
fn run(b: &Bench, vdd: f64, jobs: &[(f64, Option<Error>)], step: Step) -> Vec<(Point, Steady)> {
    let r = sm::measure(b, (vdd, true), Path::new(STORE), jobs, step).unwrap();
    for (p, s) in &r {
        assert!(s.conserved(1e-6), "{:?}: not conserved", p.error);
        assert!(s.drift().unwrap() < 1e-4, "{:?}: not settled", p.error);
    }
    r
}

/// The old window's runs `jobs` on #269's bench (stored), 2 at once.
fn old(jobs: &[(f64, Option<Error>)]) -> Vec<Point> {
    jobs.chunks(2)
        .flat_map(|ch| bm::measure_jobs(&asap7::tools_dir(), MARGIN.as_ref(), ch).unwrap())
        .collect()
}

fn show(s: &Set, marks: Option<&[[Mark; 2]; 4]>) -> String {
    s.iter()
        .enumerate()
        .map(|(i, (k, p, a))| {
            let m = |j: usize| marks.map_or("", |m| m[i][j].sign());
            format!("{k}: {p:.1}°{} / {:.1} %{}", m(0), 100.0 * a, m(1))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Per ramp: the cost, the set, its marks, the points.
fn per_ramp(pts: &[Point], ramp: f64) -> (f64, Set, [[Mark; 2]; 4]) {
    let cost = ms::rise_of(pts, ramp, Error::Phase(3, 2.0)).unwrap();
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
    (cost, ms::set_at(&cs, cost), sl::marks(&cs, cost))
}

/// The steady LVT runs of both ramps and the stored old ones.
fn both_windows() -> (Vec<Point>, Vec<Point>) {
    let b = lvt();
    let jobs: Vec<_> = RAMPS.iter().flat_map(|&r| all(r, true)).collect();
    let steady = points(&run(&b, VDD, &jobs, FINE));
    let oj: Vec<_> = RAMPS.iter().flat_map(|&r| all(r, false)).collect();
    (steady, old(&oj))
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_lvt_margins_on_steady_cycles() {
    let (steady, old) = both_windows();
    let mut fails = Vec::new();
    let mut sets = [Vec::new(), Vec::new()];
    for (w, pts) in [&old, &steady].into_iter().enumerate() {
        let name = ["old window (stored)", "steady, tick/3200"][w];
        for (i, ramp) in RAMPS.into_iter().enumerate() {
            eprintln!("### LVT 0.70 V, {name}, ramp {ramp:e} s");
            let (cost, set, marks) = per_ramp(pts, ramp);
            eprintln!(
                "  2° cost {:.4} pt; margins {}",
                100.0 * cost,
                show(&set, Some(&marks))
            );
            if w == 1 {
                let probe =
                    TINY.map(|s| ms::rise_of(pts, ramp, Error::Even(bm::EVEN.scale(s))).unwrap());
                let res = ms::fit_residual(&TINY, &probe);
                eprintln!(
                    "  resolution {res:.2e} of D (cost / resolution {:.0})",
                    cost / res
                );
                let pr = sl::premise(pts, ramp);
                for (j, (a, b)) in pr.iter().enumerate() {
                    eprintln!(
                        "    premise {}: +2 {:+.4} / −2 {:+.4} pt: {}",
                        sl::AXES[j],
                        100.0 * a,
                        100.0 * b,
                        if *a > res && *b > res {
                            "holds"
                        } else {
                            "FAILS"
                        }
                    );
                }
                let ok = sl::same_premise(&pr, &sl::PREMISE[i], res)
                    && (res / sl::RESOLUTION[i] - 1.0).abs() < 0.01
                    && (100.0 * cost - sl::COST[i]).abs() <= 6e-5
                    && same(&set, &sl::PER_RAMP[i])
                    && marks == sl::MARKS[i];
                fails.extend((!ok).then(|| format!("ramp {i}: {cost} {set:?} {marks:?} {pr:?}")));
            }
            sets[w].push(set);
        }
    }
    let derive = |s: &[Set]| sl::with_18s_amplitude(ms::smaller(&s[0], &s[1]));
    let (o, n) = (derive(&sets[0]), derive(&sets[1]));
    eprintln!(
        "### DERIVED as merged (END_EFFECT): {}",
        show(&bm::END_EFFECT, None)
    );
    eprintln!(
        "### the rule on the old window, the smaller of the ramps: {}",
        show(&o, None)
    );
    eprintln!(
        "### the rule on steady cycles, the smaller of the ramps: {}",
        show(&n, None)
    );
    assert!(fails.is_empty(), "{fails:?}");
    assert!(
        same(&o, &bm::END_EFFECT),
        "the old window gives the merged DERIVED: {o:?}"
    );
    assert!(same(&n, &bm::DERIVED), "{n:?}");
}

/// Two sets equal within `1e-9`.
fn same(a: &Set, b: &Set) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| x.0 == y.0 && (x.1 - y.1).abs() < 1e-9 && (x.2 - y.2).abs() < 1e-9)
}

/// R9: the worst sign pattern of case `(p, a)` on `set` at `ramp`:
/// every pattern at [`SCREEN`] (unmetered), the [`TOP`] worst again at
/// `tick/3200`, each × its step's own `2°` cost: (worst at [`SCREEN`],
/// worst at `tick/3200`, pattern).
fn screen(
    b: &Bench,
    (vdd, ramp): (f64, f64),
    set: Set,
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
    let base = |ramp: f64| {
        vec![
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]
    };
    let mut jobs = base(ramp);
    jobs.extend(pats.iter().map(|&x| (ramp, Some(e(x)))));
    let pts = points(&sm::measure(b, (vdd, false), Path::new(STORE), &jobs, SCREEN).unwrap());
    let unit = |pts: &[Point]| ms::rise_of(pts, ramp, Error::Phase(3, 2.0)).unwrap();
    let u = unit(&pts);
    let mut by: Vec<(f64, (u8, u8))> = pats
        .iter()
        .map(|&x| (ms::rise_of(&pts, ramp, e(x)).unwrap() / u, x))
        .collect();
    by.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut fj = base(ramp);
    fj.extend(by.iter().take(TOP).map(|&(_, x)| (ramp, Some(e(x)))));
    let fp = points(&run(b, vdd, &fj, FINE));
    let fu = unit(&fp);
    let (w, at) = by
        .iter()
        .take(TOP)
        .map(|&(_, x)| (ms::rise_of(&fp, ramp, e(x)).unwrap() / fu, x))
        .fold((f64::MIN, (0, 0)), |m, x| if x.0 > m.0 { x } else { m });
    (by[0].0, w, at)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_lvt_joint_share_and_even_budget_on_steady_cycles() {
    let b = lvt();
    let mut both: Vec<(f64, f64, f64)> = Vec::new();
    eprintln!(
        "### LVT 0.70 V, steady DERIVED {}: worst pattern × the 2° cost",
        show(&bm::DERIVED, None)
    );
    // the cut of 2026-11-14 (run notes): of #383's cases the equal shares
    // only, from the first (0.15) by R9's ladder
    let mut x = sl::CASES
        .iter()
        .find(|c| c.0 == c.1)
        .expect("an equal share")
        .0;
    loop {
        let (p, a) = (x, x);
        let mut row = Vec::new();
        for ramp in RAMPS {
            let (w100, w, at) = screen(&b, (VDD, ramp), bm::DERIVED, (p, a));
            eprintln!(
                "    phase {p} / amplitude {a}, ramp {ramp:e} s: {w:.3}× at tick/3200 (pattern {at:?}), {w100:.3}× at tick/100"
            );
            row.push(w);
        }
        let w = row[0].max(row[1]);
        both.push((p, a, w));
        // up from 0.15 while a share holds, down while it fails
        let (up, down) = (
            both.iter().any(|c| c.2 > 1.0),
            both.iter().any(|c| c.2 <= 1.0),
        );
        let next = if w <= 1.0 {
            [0.2, 0.25].into_iter().find(|&y| y > x && x >= 0.15 && !up)
        } else {
            [0.1, 0.05].into_iter().find(|&y| y < x && !down)
        };
        match next {
            Some(y) => x = y,
            None => break,
        }
    }
    let eq: Vec<(f64, f64)> = both
        .iter()
        .filter(|c| c.0 == c.1)
        .map(|c| (c.0, c.2))
        .collect();
    let j = ms::joint_share(&eq);
    eprintln!(
        "### both ramps: joint share {:?}, even budget {:?} (#383, old window: 0.15, 0.655×, 0.34×)",
        j.map(|j| (j.0, j.1)),
        j.map(|j| 1.0 - j.1)
    );
    let worst: Vec<f64> = both.iter().map(|c| c.2).collect();
    let pin: Vec<f64> = sl::LADDER.iter().map(|l| l.1).collect();
    assert!(sl::near_all(&worst, &pin, 5e-4), "{worst:?}");
    let (j, lvt) = (j.unwrap(), &recant_spice::bank_margins::LVT_070);
    assert!(j.0 == lvt.joint && (j.1 - lvt.worst).abs() < 5e-4, "{j:?}");
    // the rule as written (no band) gives the recorded device: 0.2 at 0.995×
    let (aw, rec) = (sl::as_written(&eq).unwrap(), &sl::AS_WRITTEN[0]);
    eprintln!(
        "### as written: share {}, worst {:.4}×, even budget {:.4}× (recorded)",
        aw.0,
        aw.1,
        1.0 - aw.1
    );
    assert!(
        aw.0 == rec.joint
            && (aw.1 - rec.worst).abs() < 5e-4
            && (1.0 - aw.1 - rec.even).abs() < 5e-4
    );
}
