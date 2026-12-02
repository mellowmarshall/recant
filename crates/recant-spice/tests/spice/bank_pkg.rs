//! The #18 reference bank behind a package (issue #1094;
//! src/bank_pkg.rs): the phasor steady state, the trim for `R_pkg`,
//! `L_pkg` and Q, the decks and the ceilings' arithmetic. The live ngspice
//! sweeps are in `bank_pkg_live`.

use recant_spice::bank::{Cx, Q};
use recant_spice::bank_burst::{Bench, Run, sources};
use recant_spice::bank_pkg::{Drive, Package, PkgBench};
use recant_spice::bank_pkg_summary::{
    DOMAIN_C, HEADER, eta_model, q_crossover, r_pkg_max, rail_error, scaled,
};
use recant_spice::bank_pkg_trace::trapezoid;
use std::f64::consts::PI;

fn reference() -> Bench {
    Bench::reference().expect("the data stage")
}

fn rel(a: f64, b: f64) -> f64 {
    a / b - 1.0
}

#[test]
fn pkg_none_is_the_18_bank() {
    let b = reference();
    let t = PkgBench::trimmed(&b, Package::NONE, 1.0);
    let f = PkgBench::fixed(&b, Package::NONE);
    for (a, r) in t.d.res.iter().zip(&b.d.res) {
        assert!(rel(a.lm, r.lm).abs() < 1e-12 && rel(a.rm, r.rm).abs() < 1e-12);
    }
    for ((x, y), z) in t.sources().iter().zip(f.sources()).zip(sources(&b.d, 1.0)) {
        assert_eq!((x.0, y.0), (z.0, z.0));
        assert!(rel(x.1, z.1).abs() < 1e-9 && rel(y.1, z.1).abs() < 1e-12);
        assert!((x.2 - z.2).abs() < 1e-6 && (y.2 - z.2).abs() < 1e-6);
    }
    let e = t.energies();
    assert!(rel(e.bank, b.d.loss_per_cycle()).abs() < 1e-9);
    let stored: f64 = b.d.steady().iter().map(|h| h.stored).sum();
    assert!(rel(e.stored, stored).abs() < 1e-4);
    assert_eq!(e.pkg, 0.0);
    assert!(rel(e.delivered, e.bank + e.load).abs() < 1e-9);
    assert!((e.bank * 1e15 - 87.085).abs() < 5e-4 && (e.load * 1e15 - 17.434).abs() < 5e-4);
    assert!(rail_error(&t) < 1e-12 && rail_error(&f) < 1e-12);
}

#[test]
fn pkg_trimmed_rail_is_the_target() {
    let b = reference();
    let base = PkgBench::trimmed(&b, Package { r: 1.0, l: 0.0 }, 1.0).energies();
    for pkg in [
        Package { r: 1.0, l: 0.0 },
        Package { r: 50.0, l: 0.0 },
        Package { r: 1.0, l: 20e-9 },
        Package { r: 0.0, l: 5e-9 },
    ] {
        let p = PkgBench::trimmed(&b, pkg, 1.0);
        assert_eq!(p.drive, Drive::Trimmed);
        for h in p.steady() {
            let w = p.d.w(h.k);
            assert!((h.rail - p.d.target(h.k)).abs() < 1e-12, "{pkg:?} {}", h.k);
            let y = p.y_bank(w);
            assert!(y.im.abs() < 1e-9 * w * p.d.c0(), "{pkg:?} {}: {y:?}", h.k);
            assert!((h.bank - h.rail - h.il * pkg.z(w)).abs() < 1e-12);
            let kcl = h.j - h.bank * Cx::new(0.0, w * p.d.c0()) - h.il;
            let mot = h.im.iter().fold(Cx::default(), |a, i| a + *i);
            assert!((kcl - mot).abs() < 1e-9 * h.j.abs());
        }
        let e = p.energies();
        assert!(rel(e.delivered, e.bank + e.pkg + e.load).abs() < 1e-9);
        assert!(rel(e.pkg, base.pkg * pkg.r).abs() < 1e-12 || pkg.r == 0.0);
        assert!(rel(e.load, base.load).abs() < 1e-12);
        assert!(rail_error(&p) < 1e-12);
    }
}

#[test]
fn pkg_fixed_drive_droops() {
    let b = reference();
    let r = PkgBench::fixed(&b, Package { r: 1.0, l: 0.0 });
    let l = PkgBench::fixed(&b, Package { r: 0.0, l: 2e-9 });
    assert_eq!(r.drive, Drive::Fixed);
    let t1 = b.d.target(1).abs();
    let g = r.steady();
    assert!(g[0].rail.abs() < t1 && g[0].rail.abs() > 0.5 * t1);
    let e = r.energies();
    assert!(rel(e.delivered, e.bank + e.pkg + e.load).abs() < 1e-9);
    assert!(rail_error(&r) > 1e-3 && rail_error(&l) > 1e-3);
}

#[test]
fn pkg_q_scale_retrims() {
    let b = reference();
    let pkg = Package { r: 2.0, l: 0.0 };
    let full = PkgBench::trimmed(&b, pkg, 1.0);
    let half = PkgBench::trimmed(&b, pkg, 0.5);
    for r in &half.d.res {
        let q = 2.0 * PI * r.fs() * r.lm / r.rm;
        assert!(rel(q, 0.5 * Q).abs() < 1e-9, "{}: {q}", r.k);
    }
    let (a, h) = (full.energies(), half.energies());
    assert!(rel(h.bank / a.bank, 2.0).abs() < 1e-3);
    assert!(rel(h.pkg, a.pkg).abs() < 1e-12);
    let x = q_crossover(&b, pkg).expect("a crossover");
    let e = PkgBench::trimmed(&b, pkg, x).energies();
    assert!(rel(e.bank, e.pkg).abs() < 1e-6);
    assert!(x * Q > 4000.0 && x * Q < 4600.0, "{}", x * Q);
    assert_eq!(q_crossover(&b, Package::NONE), None);
}

#[test]
fn pkg_ceilings_and_scale() {
    let b = reference();
    let mut last = 0.0;
    for eta in [0.99, 0.98, 0.95, 0.90] {
        let r = r_pkg_max(&b, eta, 0.0, 1.0).expect("a ceiling");
        assert!(r > last);
        last = r;
        assert!((eta_model(&b, Package { r, l: 0.0 }, 1.0) - eta).abs() < 1e-8);
        assert!(rel(scaled(&b, r) * DOMAIN_C, r * b.load.c).abs() < 1e-15);
    }
    let r99 = r_pkg_max(&b, 0.99, 0.0, 1.0).expect("99 %");
    assert!(r99 > 2.5 && r99 < 3.5, "{r99}");
    assert_eq!(r_pkg_max(&b, 0.999, 0.0, 1.0), None);
}

#[test]
fn pkg_decks_and_rows() {
    let b = reference();
    let run = Run::of(4);
    let cases = [
        (Package::NONE, "VP n r 0\n"),
        (Package { r: 2.0, l: 0.0 }, "RP n r 2e0\n"),
        (Package { r: 0.0, l: 5e-9 }, "LP n r 5e-9 IC="),
        (Package { r: 2.0, l: 5e-9 }, "RP n p 2e0\nLP p r 5e-9 IC="),
    ];
    for (pkg, want) in cases {
        let p = PkgBench::trimmed(&b, pkg, 1.0);
        let d = p.deck(run);
        assert!(d.contains(want), "{pkg:?}:\n{d}");
        assert!(d.contains("RL r l ") && d.contains("VSUS sus n 0") && d.contains(" uic\n"));
        let ics = d.lines().filter(|l| l.contains("IC=")).count();
        assert_eq!(ics, 2 + 2 * p.d.res.len() + usize::from(pkg.l > 0.0));
        assert_eq!(p.x0().len(), 3 + 2 * p.d.res.len());
        assert!(d.contains(&format!(".save {}", p.vectors().join(" "))));
    }
    let rc = recant_spice::bank::ramp_fraction();
    assert_eq!(trapezoid(rc, 0.0), 1.0);
    assert_eq!(trapezoid(rc, PI), 0.0);
    assert!((trapezoid(rc, PI / 2.0) - 0.5).abs() < 1e-12);
    assert!((trapezoid(rc, -PI / 2.0) - 0.5).abs() < 1e-12);
    let cols = HEADER.lines().next().map_or(0, |l| l.matches('|').count());
    assert_eq!(
        HEADER.lines().nth(1).map(|l| l.matches('|').count()),
        Some(cols)
    );
}
