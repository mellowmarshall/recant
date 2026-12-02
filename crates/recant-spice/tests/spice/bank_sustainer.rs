//! The real sustainer's bench and decks (issue #1097;
//! src/bank_sustainer.rs): the held detuned bank, the clamp's windows, the
//! deck's driver, meters and integrals, and the summary's η. The live
//! ngspice sweeps are in `bank_sustainer_live`.

use recant_spice::bank::Cx;
use recant_spice::bank_burst::Bench;
use recant_spice::bank_pkg::{Package, PkgBench};
use recant_spice::bank_sustainer::{
    EDGE, Pulses, QUANTITIES, Run, SAMPLES, SERVO, SusBench, Topology,
};
use recant_spice::bank_sustainer_summary::{HEADER, Point, eta_142};
use recant_spice::bank_sustainer_trace::Window;
use recant_spice::deck::Tools;
use recant_spice::devices::{Device, Pair};
use std::f64::consts::PI;

fn reference() -> Bench {
    Bench::reference().expect("the data stage")
}

fn rel(a: f64, b: f64) -> f64 {
    a / b - 1.0
}

fn pair() -> Pair {
    let d = |m: &str| Device {
        model: m.into(),
        l: 2e-8,
        nfin: 3,
    };
    Pair {
        nmos: d("nmos_lvt"),
        pmos: d("pmos_lvt"),
    }
}

fn tools() -> Tools {
    Tools {
        ngspice: "ngspice".into(),
        lib_dir: "lib".into(),
        osdi: "b.osdi".into(),
        models: "m.lib".into(),
    }
}

fn bench(ppm: f64, t: Topology, nfin: u32) -> SusBench {
    SusBench::new(&reference(), ppm, t, &pair(), nfin, 25.0)
}

#[test]
fn sustainer_held_bank_is_the_18_bank_and_detunes() {
    let b = reference();
    let held = SusBench::held(&b, 0.0);
    let t = PkgBench::trimmed(&b, Package::NONE, 1.0);
    for (x, y) in held.sources().iter().zip(t.sources()) {
        assert_eq!(x.0, y.0);
        assert!(rel(x.1, y.1).abs() < 1e-9 && (x.2 - y.2).abs() < 1e-6);
    }
    let e = held.energies();
    assert!((e.bank * 1e15 - 87.085).abs() < 5e-4 && (e.load * 1e15 - 17.434).abs() < 5e-4);
    for ppm in [143.0, -286.0] {
        let p = SusBench::held(&b, ppm);
        let s = (1.0 + ppm * 1e-6).powi(2);
        for (a, r) in p.d.res.iter().zip(&b.d.res) {
            assert!(rel(a.lm * s, r.lm).abs() < 1e-12);
        }
        for h in p.steady() {
            assert!((h.rail - p.d.target(h.k)).abs() < 1e-12, "{ppm} {}", h.k);
        }
        let e = p.energies();
        assert!(rel(e.delivered, e.bank + e.load).abs() < 1e-9);
        let reactive =
            p.j.iter()
                .zip(&held.j)
                .any(|(a, z)| a.im.abs() > 0.5 * z.re.abs());
        assert!(reactive, "{ppm}: {:?}", p.j);
    }
}

#[test]
fn sustainer_clamp_windows() {
    let s = bench(0.0, Topology::Zvs(Pulses::Flat(1.0)), 4);
    let f = s.flat();
    assert!((f - 0.4 * PI).abs() < 1e-12);
    assert_eq!(s.windows(), vec![(-f, f)]);
    let e = bench(0.0, Topology::Zvs(Pulses::Edges(0.25)), 4).windows();
    assert_eq!(e.len(), 2);
    assert!((e[0].0 + f).abs() < 1e-12 && (e[1].1 - f).abs() < 1e-12);
    assert!((e[0].1 - e[0].0 - 0.5 * f).abs() < 1e-12);
    assert!(bench(0.0, Topology::Ideal, 4).windows().is_empty());
    assert!(bench(0.0, Topology::Linear(SERVO), 4).windows().is_empty());
}

#[test]
fn sustainer_zvs_deck() {
    let s = bench(0.0, Topology::Zvs(Pulses::Flat(1.0)), 8);
    assert_eq!(s.nfin(), 8);
    let d = s.deck(&tools(), Run::ZVS);
    assert!(d.contains("NP d gp vdd vdd pmos_lvt L=2e-8 nfin=8\n"));
    assert!(d.contains("NN d gn 0 0 nmos_lvt L=2e-8 nfin=8\n"));
    assert!(d.contains("VDD vdd 0 7e-1\nVSUS d n 0\n") || d.contains("VSUS d n 0\n"));
    assert!(d.contains("VMGP gpx gp 0\nVMGN gnx gn 0\n"));
    let t = 1e-7;
    let (on, td_p, td_n) = (0.4 * t, 0.8 * t - EDGE / 2.0, 0.3 * t - EDGE / 2.0);
    let pulse = |g: &str, step: f64, td: f64| {
        format!(
            "V{g}1 {g}x {g}0 PULSE(0 {step:e} {td:e} {EDGE:e} {EDGE:e} {:e} {t:e})",
            on - EDGE
        )
    };
    let lines: Vec<&str> = d.lines().collect();
    let close = |want: String| {
        let w: Vec<&str> = want.split(['(', ')', ' ']).collect();
        lines.iter().any(|l| {
            let x: Vec<&str> = l.split(['(', ')', ' ']).collect();
            x.len() == w.len()
                && x.iter().zip(&w).all(|(a, b)| {
                    a == b
                        || matches!((a.parse::<f64>(), b.parse::<f64>()),
                            (Ok(p), Ok(q)) if (p - q).abs() <= 1e-9 * q.abs().max(1e-12))
                })
        })
    };
    assert!(close(pulse("gp", -0.7, td_p)), "{d}");
    assert!(close(pulse("gn", 0.7, td_n)), "{d}");
    assert!(d.contains("Vgp0 gp0 0 7e-1\n") && d.contains("Vgn0 gn0 0 0e0\n"));
    for q in QUANTITIES {
        assert!(d.contains(&format!("C{q} e{q} 0 1e-12 IC=0\n")), "{q}");
    }
    let r = s.bank.d.res.len();
    assert_eq!(
        d.lines().filter(|l| l.contains("IC=")).count(),
        2 + 2 * r + 7
    );
    let t0 = Run::ZVS.start() as f64 * t;
    assert!(d.contains(&format!("u(time-{t0:e})")));
    let tran = format!(
        ".tran {:e} {:e} {:e} {:e} uic",
        t / 64.0,
        800.0 * t,
        t0 - t / 64.0,
        t / 4096.0
    );
    assert!(d.contains(&tran), "{tran}\n{d}");
    assert!(d.contains("pre_osdi b.osdi\n") && d.contains(".include m.lib\n.temp 25\n"));
    assert!(d.contains(&format!("print {}\n", s.vectors().join(" "))));
    assert_eq!(SAMPLES, 64);
}

#[test]
fn sustainer_linear_and_ideal_decks() {
    let s = bench(143.0, Topology::Linear(SERVO), 4);
    let d = s.deck(&tools(), Run::LINEAR);
    assert!(d.contains("BT tg 0 V=3.5e-1+(") && s.target_expr().matches("cos(").count() == 5);
    let on = format!("{:e}", 0.7 - SERVO.bias);
    let bcgp = format!("BCgp cgp0 0 V=min(max({on}-1e3*(v(tg)-v(n)),0),7e-1)\n");
    assert!(d.contains(&bcgp), "{d}");
    assert!(d.contains("BCgn cgn0 0 V=min(max(1.5e-1+1e3*(v(n)-v(tg)),0),7e-1)\n"));
    assert!(d.contains(&format!("CCgp cgp 0 1e-13 IC={on}\nBGgp gpx 0 V=v(cgp)\n")));
    assert!(!d.contains("PULSE") && !d.contains(" SIN("));
    let i = bench(0.0, Topology::Ideal, 4);
    let d = i.deck(&tools(), Run::IDEAL);
    assert_eq!(d.lines().filter(|l| l.contains(" 0 d SIN(0 ")).count(), 5);
    assert!(!d.contains("VDD ") && !d.contains("NP "));
    let q = i.integrals();
    assert_eq!(q[0].expr, q[3].expr);
    assert_eq!((q[1].expr.as_str(), q[2].expr.as_str()), ("0", "0"));
    assert!(q[..6].iter().all(|x| x.scale == 1e15) && q[6].scale == 1e21);
    assert_eq!(Topology::Zvs(Pulses::Edges(0.3)).name(), "ZVS edges 2×0.30");
}

#[test]
fn sustainer_point_arithmetic() {
    let s = bench(0.0, Topology::Zvs(Pulses::Flat(1.0)), 8);
    let w = Window {
        supply: 100e-15,
        gate: 1e-15,
        gate_net: 0.0,
        delivered: 90e-15,
        bank: 75e-15,
        load: 15e-15,
        stored_change: 0.0,
        residual: 0.0,
        convergence: 0.0,
        i_rms: 1e-5,
        i_peak: 5e-5,
        rail_vs_target: 1e-2,
        rail_vs_trapezoid: 1e-2,
        ripple: 1e-3,
        sag: 1e-3,
        v1_ratio: 0.9,
        v1_phase: 1.0,
    };
    let p = Point::of(&s, w);
    assert_eq!(p.nfin, 8);
    assert!(rel(p.drv_loss(), 11e-15).abs() < 1e-12 && rel(p.channel(), 10e-15).abs() < 1e-12);
    assert!(rel(p.eta_drv(), 90.0 / 101.0).abs() < 1e-12);
    assert!(rel(p.ct_v2, 19.6e-12).abs() < 1e-12);
    assert!((p.eta_wall() - (1.0 - 86e-15 / p.ct_v2)).abs() < 1e-12);
    assert!((p.eta_all() - (1.0 - 101e-15 / p.ct_v2)).abs() < 1e-12);
    assert!((eta_142(&p, 1.0) - (1.0 - w.bank / p.ct_v2)).abs() < 1e-15);
    let cols = HEADER.lines().next().map_or(0, |l| l.matches('|').count());
    assert_eq!(p.row().matches('|').count(), cols);
    assert_eq!(
        HEADER.lines().nth(1).map(|l| l.matches('|').count()),
        Some(cols)
    );
    assert!(Cx::new(3.0, 4.0).abs() == 5.0);
}
