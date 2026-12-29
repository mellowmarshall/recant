use super::*;
use crate::{
    case::Stimulus,
    endurance::{judge, stability},
    energy::Meter,
    metrology::state,
};
use std::f64::consts::TAU;

#[derive(Default)]
struct Fault {
    drain: f64,
    unclosed: f64,
    port: f64,
    crest: f64,
    trough: f64,
    phase: f64,
    stop: Option<f64>,
    late: Option<&'static str>,
    off: bool,
}

fn run(settings: Value, f: Fault) -> Value {
    let c: Case = serde_json::from_value(settings).unwrap();
    let count = c.cycles as usize;
    let time: Vec<_> = (0..=(count + 6) * 100).map(|i| i as f64 * 1e-8).collect();
    let units: Vec<_> = time.iter().map(|t| (t - c.enable_s) * 1e6).collect();
    let n = time.len();
    let power = if f.off { 0. } else { 1. };
    let mut data = HashMap::from([
        ("time".into(), time.clone()),
        ("bat".into(), vec![power; n]),
        (
            "i(vbat)".into(),
            vec![f.drain - f.unclosed - power - f.port; n],
        ),
        ("i(vdie)".into(), vec![f.port; n]),
        (
            "i(ltank)".into(),
            time.iter()
                .map(|t| (2. * (1e-4 - f.drain * t)).sqrt())
                .collect(),
        ),
        (
            "gate".into(),
            time.iter()
                .map(|t| if *t >= c.reverse_s { 1.8 } else { 0. })
                .collect(),
        ),
    ]);
    for k in 0..4 {
        let angle = 0.5 + k as f64 / 4. + if k == 1 { f.phase / 360. } else { 0. };
        let wave = units
            .iter()
            .map(|&u| {
                let mut y = (TAU * (u - angle)).sin();
                if k == 2 && u > 19. {
                    y *= 1. + if y > 0. { f.crest } else { f.trough };
                }
                if f.stop.is_some_and(|stop| u > stop)
                    || (f.late == Some("edge") && k == 2 && (108.9..109.6).contains(&u))
                {
                    y = -1.;
                }
                (1. + y) * 0.9
            })
            .collect();
        data.insert(format!("d_ck{k}"), wave);
    }
    let words: Vec<_> = units
        .iter()
        .map(|&u| {
            if c.stimulus == Stimulus::Active {
                state(u.max(0.) as isize)
            } else {
                [(0, 0); 3]
            }
        })
        .collect();
    rails(&mut data, &words);
    for (i, _) in units.iter().enumerate().filter(|(_, u)| **u > 108.) {
        if f.late == Some("rail") {
            data.get_mut("x0b01c0z1h").unwrap()[i] = 0.6;
        }
        if f.late == Some("word") {
            data.get_mut("x0b01c0z1h").unwrap()[i] = 1.8;
            data.get_mut("x0b01c0z0h").unwrap()[i] = 0.;
        }
    }
    let t = Trace::new(data).unwrap();
    let e = cycles(&t, &c, c.enable_s + 0.25e-6).unwrap();
    let used = &e.rows[8..];
    let mut m = Meter::new(Window::new(&t, used[0].a, used.last().unwrap().b).unwrap());
    m.source("bat", "bat", "0", "battery").unwrap();
    m.r("bat", "0", 1., "coil_copper").unwrap();
    m.port("die", "bat", "core").unwrap();
    m.l("tank", 1., "coil_field").unwrap();
    let energy = m.finish().unwrap();
    let mut logic = Logic::default();
    for (i, row) in used.iter().enumerate() {
        logic.record(
            read(&t, row.peak.unwrap(), c.vdd).unwrap(),
            c.stimulus,
            i as isize,
        );
    }
    let mut out = json!({
        "stability":stability(&t,&c,used,e.oscillating,Some(&energy)).unwrap(),
        "verdicts":{"energy":energy.closed(),"logic":logic.valid(),"edges":used.iter().all(|r|r.clean)}
    });
    if c.reverse_s < 1e-3 {
        let (home, path) = crate::reversal::direction(&t, &c, &e.rows, true).unwrap();
        logic = path.unwrap();
        out["verdicts"]["returned"] = home.returned_home.into();
        out["verdicts"]["logic"] = logic.valid().into();
    }
    judge(&mut out, &c, &logic);
    out
}

fn reject(settings: Value, f: Fault, reason: &str) -> Value {
    let out = run(settings, f);
    assert_eq!(out["passed"], false, "{out}");
    assert_eq!(out["endurance_verified"], false);
    assert_eq!(out["tank_stable"], false);
    assert_eq!(out["stability_failures"], json!([reason]), "{out}");
    out
}

#[test]
fn long_healthy_run_and_custom_minimum() {
    let out = run(
        case(),
        Fault {
            drain: 0.002,
            crest: -0.003,
            phase: 3.,
            ..Fault::default()
        },
    );
    assert_eq!(out["endurance_verified"], true, "{out}");
    assert!(out["stability"]["cycles"].as_u64().unwrap() >= 100);
    for (key, max) in [
        ("crest_droop_pct", 0.5),
        ("tank_drain_pct", 0.5),
        ("quad_err_deg", 5.),
    ] {
        assert!(out["stability"][key].as_f64().unwrap() < max);
    }
    let mut c = case();
    c["min_cycles"] = 120.into();
    reject(c, Fault::default(), "min_cycles");
}

#[test]
fn exactly_one_hundred_measured_cycles_required() {
    for n in [99, 100] {
        let mut c = case();
        c["cycles"] = (n + 9).into();
        let out = run(c, Fault::default());
        assert_eq!(out["stability"]["cycles"], n);
        assert_eq!(out["passed"], n == 100);
        assert_eq!(out["endurance_verified"], n == 100);
    }
}

#[test]
fn short_active_run_keeps_drain_telemetry_without_gating() {
    let mut c = case();
    c["cycles"] = 24.into();
    c["stimulus"] = "active".into();
    c["endurance_required"] = false.into();
    let out = run(
        c,
        Fault {
            drain: 0.02,
            ..Fault::default()
        },
    );
    assert_eq!(out["passed"], true, "{out}");
    assert_eq!(out["endurance_verified"], false);
    assert_eq!(out["tank_stable"], false);
    assert!(out["verdicts"].get("tank_stable").is_none());
    assert_eq!(out["stability_failures"], json!(["tank_drain"]));
    assert!((out["stability"]["tank_drain_pct"].as_f64().unwrap() - 2.).abs() < 1e-8);
}

#[test]
fn required_active_run_rejects_drain() {
    let mut c = case();
    c["stimulus"] = "active".into();
    let out = reject(
        c,
        Fault {
            drain: 0.02,
            ..Fault::default()
        },
        "tank_drain",
    );
    assert_eq!(out["verdicts"]["tank_stable"], false);
}

#[test]
fn silicon_port_work_counts_once() {
    let out = run(
        case(),
        Fault {
            drain: 0.02,
            port: 3.,
            ..Fault::default()
        },
    );
    assert_eq!(out["endurance_verified"], true);
    assert!((out["stability"]["tank_drain_pct"].as_f64().unwrap() - 0.5).abs() < 1e-8);
    assert!(out["stability"]["residual_pct"].as_f64().unwrap() < 1e-8);
}

#[test]
fn crest_rise() {
    let out = reject(
        case(),
        Fault {
            crest: 0.04,
            ..Fault::default()
        },
        "crest_rise",
    );
    assert!((out["stability"]["crest_rise_pct"].as_f64().unwrap() - 4.).abs() < 1e-8);
}

#[test]
fn trough_rise() {
    let out = reject(
        case(),
        Fault {
            trough: 0.021,
            ..Fault::default()
        },
        "trough_rise",
    );
    assert!((out["stability"]["trough_rise_pct"].as_f64().unwrap() - 2.1).abs() < 1e-8);
}

#[test]
fn nonfinite_rails_do_not_pass_as_zero() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut pairs = [[1.8, 0.]; 18];
        pairs[1][1] = value;
        let r = metrology::decode(&pairs, 1.8);
        if value != f64::INFINITY {
            assert_eq!(r.word, [(0, 0); 3]);
        }
        assert!(r.bad > 0);
    }
}

#[test]
fn early_pass_then_crest_droop_or_stop() {
    let mut c = case();
    c["cycles"] = 16.into();
    c["endurance_required"] = false.into();
    c["min_cycles"] = 6.into();
    let fault = || Fault {
        crest: -0.04,
        ..Fault::default()
    };
    assert_eq!(run(c.clone(), fault())["passed"], true);
    c["cycles"] = 24.into();
    reject(c, fault(), "crest_droop");
    reject(case(), fault(), "crest_droop");
    reject(
        case(),
        Fault {
            stop: Some(110.),
            ..Fault::default()
        },
        "oscillation",
    );
    for stop in [20., 72.] {
        let out = run(
            case(),
            Fault {
                stop: Some(stop),
                ..Fault::default()
            },
        );
        assert_eq!(
            out["stability_failures"],
            json!(["min_cycles", "oscillation"])
        );
    }
}

#[test]
fn both_signs_of_drain_fail_with_a_balanced_ledger() {
    for drain in [-0.05, 0.05] {
        let out = reject(
            case(),
            Fault {
                drain,
                ..Fault::default()
            },
            "tank_drain",
        );
        assert_eq!(out["verdicts"]["energy"], true);
        assert_eq!(out["verdicts"]["logic"], true);
        assert!((out["stability"]["tank_drain_pct"].as_f64().unwrap() - 5.).abs() < 1e-8);
    }
}

#[test]
fn zero_dissipation_has_no_drain_ratio() {
    let out = reject(
        case(),
        Fault {
            off: true,
            ..Fault::default()
        },
        "tank_drain",
    );
    assert!(out["stability"]["tank_drain_pct"].is_null());
}

#[test]
fn trough_droop() {
    reject(
        case(),
        Fault {
            trough: -0.04,
            ..Fault::default()
        },
        "trough_droop",
    );
}

#[test]
fn constant_phase_limit() {
    let f = || Fault {
        phase: 20.,
        ..Fault::default()
    };
    let out = reject(case(), f(), "quadrature");
    assert!((out["stability"]["quad_err_deg"].as_f64().unwrap() - 20.).abs() < 0.001);
    let mut c = case();
    c["quad_limit_deg"] = 21.into();
    assert_eq!(run(c, f())["passed"], true);
    let mut short = case();
    short["endurance_required"] = false.into();
    short["cycles"] = 22.into();
    reject(
        short,
        Fault {
            phase: -20.,
            ..Fault::default()
        },
        "quadrature",
    );
}

#[test]
fn constant_reversal_compares_to_zero() {
    let mut c = case();
    c["cycles"] = 24.into();
    c["endurance_required"] = false.into();
    c["reverse_s"] = 12.75e-6.into();
    assert_eq!(run(c, Fault::default())["passed"], true);
}

#[test]
fn late_rail_word_and_phase_slip() {
    for (late, reason) in [("rail", "rails"), ("word", "words")] {
        reject(
            case(),
            Fault {
                late: Some(late),
                ..Fault::default()
            },
            reason,
        );
    }
    let out = run(
        case(),
        Fault {
            late: Some("edge"),
            ..Fault::default()
        },
    );
    assert_eq!(out["passed"], false);
    assert_eq!(out["stability"]["checks"]["phase_slips"], false);
}

#[test]
fn steady_energy_catches_unclosed_tank_drain_within_envelope_limits() {
    let out = reject(
        case(),
        Fault {
            drain: 0.005,
            unclosed: 0.005,
            ..Fault::default()
        },
        "steady_energy",
    );
    assert_eq!(out["stability"]["checks"]["steady_energy"], false);
    assert_eq!(out["stability"]["checks"]["tank_drain"], true);
    assert_eq!(out["stability"]["checks"]["crest_droop"], true);
    assert_eq!(out["stability"]["checks"]["trough_droop"], true);
    assert_eq!(out["stability"]["checks"]["quadrature"], true);
    assert_eq!(out["verdicts"]["tank_stable"], false);
    assert_eq!(out["verdicts"]["energy"], false);
    assert!((out["stability"]["tank_drain_pct"].as_f64().unwrap() - 0.5).abs() < 1e-8);
    assert!((out["stability"]["residual_pct"].as_f64().unwrap() - 0.5).abs() < 1e-8);
}

#[test]
fn stability_failures_are_deterministically_sorted() {
    let out = run(
        case(),
        Fault {
            drain: 0.05,
            crest: -0.04,
            phase: 20.,
            ..Fault::default()
        },
    );
    assert_eq!(
        out["stability_failures"],
        json!(["crest_droop", "quadrature", "tank_drain"])
    );
}
