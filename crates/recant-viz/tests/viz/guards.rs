//! Degenerate inputs: the escaping round trip, the scales' guards, and
//! the views refusing (never drawing NaN or infinity from) a broken copy
//! of the real trace and the real energy comparison.

use recant_engine::cases;
use recant_engine::ledger::Mode;
use recant_engine::prices::{Prices, Tables};
use recant_engine::tank_trace;
use recant_viz::charge_run::{Charge, counts};
use recant_viz::energy_view::{self, comparison};
use recant_viz::markup::{Doc, escape, px};
use recant_viz::page::html;
use recant_viz::report::{Options, Report};
use recant_viz::scale::{Linear, Log10, decade, nice_step};
use recant_viz::tank_view::{self, TankPanel};

use crate::xml::parse;

#[test]
fn the_five_specials_round_trip_through_the_reader() {
    let raw = "< > & \" ' — φ0 &amp;";
    let esc = escape(raw);
    for c in ['<', '>', '"', '\''] {
        assert!(!esc.contains(c), "{esc}");
    }
    let ents = ["&amp;", "&lt;", "&gt;", "&quot;", "&#39;"];
    for (i, _) in esc.match_indices('&') {
        assert!(ents.iter().any(|e| esc[i..].starts_with(e)), "{esc}");
    }
    let mut doc = Doc::new();
    doc.open("g", &[("data-x", &raw)]);
    doc.text_el("text", &[("data-y", &raw)], raw);
    doc.text(raw);
    let root = parse(&doc.finish()).unwrap();
    assert_eq!(root.attr("data-x"), Some(raw));
    assert_eq!(root.children[0].attr("data-y"), Some(raw));
    assert_eq!(root.children[0].text, raw);
    assert_eq!(root.text, raw);
}

#[test]
fn the_scales_and_coordinates_never_give_nan_or_infinity() {
    for bad in [0.0, -3.0, f64::NAN, f64::INFINITY] {
        assert_eq!(nice_step(bad, 5), 1.0);
        assert_eq!(px(bad / 0.0), "0.00");
    }
    assert_eq!(px(-0.001), "0.00");
    let flat = Linear {
        d0: 2.0,
        d1: 2.0,
        r0: 10.0,
        r1: 90.0,
    };
    assert_eq!(flat.at(2.0), 10.0);
    assert!(flat.ticks(5).is_empty());
    let wide = Linear {
        d0: 0.0,
        d1: f64::INFINITY,
        r0: 10.0,
        r1: 90.0,
    };
    assert_eq!(wide.at(1.0), 10.0);
    assert!(wide.ticks(5).is_empty());
    let ok = Linear::zero_to(0.0, 10.0, 90.0);
    assert_eq!((ok.d0, ok.d1), (0.0, 1.0));
    assert_eq!(ok.at(f64::NAN), 10.0);
    let log = Log10::around(0.0, -1.0, 0.0, 100.0);
    assert_eq!((log.e0, log.e1), (0, 1));
    for v in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(log.at(v), 0.0);
    }
    let one = Log10 {
        e0: 2,
        e1: 2,
        r0: 0.0,
        r1: 100.0,
    };
    assert!(one.at(500.0).is_finite());
    assert!(one.ticks().iter().all(|(x, _)| x.is_finite()));

    let tiny = nice_step(1e-320, 10_000);
    assert!(tiny.is_finite() && tiny > 0.0);
    let tiny_lin = Linear::zero_to(1e-320, 0.0, 100.0);
    assert!(tiny_lin.d1.is_finite() && tiny_lin.d1 > 0.0);
    assert!(tiny_lin.ticks(10_000).iter().all(|(x, _)| x.is_finite()));
    let offset = Linear {
        d0: 1e20,
        d1: 1e20 + 1e5,
        r0: 0.0,
        r1: 100.0,
    };
    assert!(offset.ticks(5).is_empty());
    let extreme_log = Log10 {
        e0: i32::MIN,
        e1: i32::MAX,
        r0: 0.0,
        r1: 100.0,
    };
    assert!(extreme_log.at(1.0).is_finite());
    assert_eq!(decade(i32::MIN), format!("1e{}", i32::MIN));
    assert_eq!(decade(i32::MAX), format!("1e{}", i32::MAX));

    let steps = [vec![Charge::Live], vec![Charge::Peak, Charge::NullZero]];
    assert_eq!(counts(&steps, 0, 2, 0), [0, 0, 0, 0]);
    assert_eq!(counts(&steps, 3, 0, 2), [0, 0, 0, 0]);
    assert_eq!(counts(&steps, 1, 0, 2), [0, 0, 0, 1]);
}

#[test]
fn a_broken_trace_is_refused_not_drawn() {
    let c = cases::all()
        .unwrap()
        .into_iter()
        .find(|c| c.key == "crc32")
        .unwrap();
    let real = tank_trace::rows(c.run.engine.array().config(), Mode::Gated).unwrap();
    let panel = |t| TankPanel {
        kernel: c.name,
        key: c.key,
        trace: t,
        window: 64,
    };
    assert!(tank_view::svg(&panel(&real)).is_ok());
    let mut empty = real.clone();
    empty.rows.clear();
    let e = tank_view::svg(&panel(&empty)).unwrap_err();
    assert!(e.contains("no cycles"), "{e}");
    let mut nan = real.clone();
    nan.rows[3].op_stages[2] = f64::NAN;
    assert!(tank_view::svg(&panel(&nan)).is_err());
    let mut neg = real.clone();
    neg.rows[5].data_f = -1e-12;
    assert!(tank_view::svg(&panel(&neg)).is_err());
    // A bad cycle past the window is not drawn, but it breaks the
    // run's mean, which is stated: refused.
    let mut late = real.clone();
    let last = late.rows.len() - 1;
    late.rows[last].data_f = f64::INFINITY;
    assert!(tank_view::svg(&panel(&late)).is_err());
}

#[test]
fn a_broken_energy_comparison_is_refused_not_drawn() {
    let cs = cases::all().unwrap();
    let prices = Prices::all(&Tables::committed().unwrap()).unwrap();
    let real = comparison(&cs, &prices[0]).unwrap();
    assert!(real.check().is_ok());
    let mut zero = real.clone();
    zero.rows[0].baseline_j = 0.0;
    assert!(zero.check().is_err());
    assert!(energy_view::svg(&zero).is_err());
    let mut inf = real.clone();
    inf.rows[2].clocked.1 = f64::INFINITY;
    assert!(energy_view::svg(&inf).is_err());
    let mut nan = real.clone();
    nan.rows[4].gated.0 = f64::NAN;
    assert!(energy_view::svg(&nan).is_err());
}

#[test]
fn the_page_is_refused_when_a_view_is() {
    let mut r = Report::gather(Options::default()).unwrap();
    assert!(html(&r).is_ok());
    r.traces[2].rows.clear();
    assert!(html(&r).is_err());
}
