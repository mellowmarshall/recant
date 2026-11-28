//! View 6 against `recant_sim::ballast` on each kernel's engine trace
//! (`recant_engine::tank_trace::rows`).

use recant_engine::cases;
use recant_engine::ledger::Mode;
use recant_engine::tank_trace::{self, Trace};
use recant_sim::ballast::{ballast_trace, tank_for};
use recant_spice::bank_lock_ballast::BALLAST;
use recant_viz::ballast_view::{overlay, svg};
use recant_viz::tank_view::TankPanel;

use crate::expect::{Expect, check};
use crate::xml::parse;

/// View 6: the first `window` cycles of `t` and the model's ballast on
/// the tank sized to the whole run.
pub fn expect(t: &Trace, window: usize) -> Expect {
    let active: Vec<f64> = t.rows.iter().map(|r| r.data_f).collect();
    let tank = tank_for(&active).unwrap();
    let model = ballast_trace(&active, tank).unwrap();
    let mut e = Expect::new();
    for (c, (r, b)) in t.rows.iter().zip(&model).take(window).enumerate() {
        e.insert(("data_f".into(), c), r.data_f);
        e.insert(("ballast_trace".into(), c), *b);
        e.insert(("ballast_f".into(), c), r.ballast_f);
        e.insert(("total_f".into(), c), r.data_f + b);
    }
    e.insert(("tank_f".into(), 0), tank);
    e
}

fn traces() -> Vec<(cases::Case, Trace)> {
    cases::all()
        .unwrap()
        .into_iter()
        .map(|c| {
            assert!(c.matches_golden, "{} is not its golden function", c.name);
            let t = tank_trace::rows(c.run.engine.array().config(), Mode::Gated).unwrap();
            (c, t)
        })
        .collect()
}

fn panel<'a>(c: &'a cases::Case, t: &'a Trace, window: usize) -> TankPanel<'a> {
    TankPanel {
        kernel: c.name,
        key: c.key,
        trace: t,
        window,
    }
}

#[test]
fn every_ballast_datum_is_the_engine_trace_or_recant_sims_ballast() {
    let all = traces();
    assert_eq!(all.len(), 6);
    for window in [64, 16] {
        for (c, t) in &all {
            let p = panel(c, t, window);
            let root = parse(&svg(&p).unwrap()).unwrap();
            assert_eq!(root.attr("data-view"), Some("ballast"));
            assert_eq!(root.attr("data-kernel"), Some(c.key));
            assert_eq!(root.attr("data-mode"), Some("Gated"));
            let want = expect(t, window);
            assert_eq!(want.len(), p.shown() * 4 + 1);
            check(&root, &want);
        }
    }
}

#[test]
fn the_tank_is_the_peak_load_and_the_total_is_flat() {
    // The physics of #2 §4.1 on the real traces: the tank is the run's
    // peak data load, the model's total is that tank every cycle, and the
    // engine's binary-weighted plan is within half its smallest group.
    for (c, t) in traces() {
        let o = overlay(&panel(&c, &t, 64)).unwrap();
        assert_eq!(o.tank_f.to_bits(), t.peak_f().to_bits(), "{}", c.key);
        assert!(o.tank_f > 0.0);
        let lsb = f64::from(BALLAST.step) * t.stage.c;
        for (r, b) in t.rows.iter().zip(&o.ballast_f) {
            assert!(*b >= 0.0);
            assert!(
                ((r.data_f + b) - o.tank_f).abs() <= o.tank_f * 1e-12,
                "{}",
                c.key
            );
            assert!(((r.data_f + r.ballast_f) - o.tank_f).abs() <= lsb / 2.0 + o.tank_f * 1e-12);
        }
    }
}

#[test]
fn the_ballast_view_names_data_ballast_and_total_apart() {
    let all = traces();
    let (c, t) = all.iter().find(|(c, _)| c.key == "crc32").unwrap();
    let p = panel(c, t, 64);
    let text = svg(&p).unwrap();
    let root = parse(&text).unwrap();
    let words = root.all_text();
    for s in [
        "data (data_f)",
        "ballast (ballast_trace)",
        "engine ballast (ballast_f)",
        "total load",
        "capacitance (pF)",
        &format!("first 64 of {} cycles", t.rows.len()),
    ] {
        assert!(words.contains(s), "no {s}");
    }
    // Drawn total first; only the engine's planned ballast is dashed.
    let lines: Vec<Option<&str>> = root
        .find("polyline")
        .iter()
        .map(|l| l.attr("class"))
        .collect();
    assert_eq!(lines, [Some("l3"), Some("l0"), Some("l1"), Some("l6 dash")]);
    assert_eq!(text, svg(&p).unwrap());
}

#[test]
fn a_broken_trace_is_refused_by_the_ballast_view() {
    let all = traces();
    let (c, real) = all.iter().find(|(c, _)| c.key == "crc32").unwrap();
    assert!(svg(&panel(c, real, 64)).is_ok());
    let mut empty = real.clone();
    empty.rows.clear();
    assert!(svg(&panel(c, &empty, 64)).is_err());
    let mut nan = real.clone();
    nan.rows[3].data_f = f64::NAN;
    assert!(svg(&panel(c, &nan, 64)).is_err());
    let mut neg = real.clone();
    neg.rows[5].ballast_f = -1e-15;
    assert!(svg(&panel(c, &neg, 64)).is_err());
    // A bad load past the window is not drawn, but the tank is the whole
    // run's: refused.
    let mut late = real.clone();
    let last = late.rows.len() - 1;
    late.rows[last].data_f = f64::INFINITY;
    assert!(svg(&panel(c, &late, 64)).is_err());
    assert!(overlay(&panel(c, &late, 64)).is_err());
    let raw = "<CRC & \"q\" 'r'>";
    let named = TankPanel {
        kernel: raw,
        key: raw,
        trace: real,
        window: 8,
    };
    let text = svg(&named).unwrap();
    assert!(!text.contains(raw));
    let root = parse(&text).unwrap();
    assert_eq!(root.attr("data-kernel"), Some(raw));
    assert!(root.all_text().contains(raw));
}
