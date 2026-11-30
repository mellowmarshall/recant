//! View 5 against `recant_sim::scenario::tid_conduction_sweep` on the
//! committed #16 thresholds, and against the #40 scenario report that
//! `recant-calibrate --scenarios` prints from the same sweep.

use recant_energy::scenario::{
    ASAP7_FLAVORS, TID_REPORT_SHIFTS_V, TID_REPORT_VDDS_V, TID_SHIFTS_V,
};
use recant_engine::prices::Tables;
use recant_sim::scenario::{max_tid_shift_v, tid_conduction_sweep};
use recant_viz::tid_view::{TidSweep, svg, tag};

use crate::expect::{Expect, check, data};
use crate::xml::parse;

/// View 5 at `vdd`: each flavor's margin at each shift, and its largest
/// shift.
pub fn expect(vdd: f64) -> Expect {
    let mut e = Expect::new();
    for fl in ASAP7_FLAVORS {
        let pts = tid_conduction_sweep(fl, vdd, &TID_SHIFTS_V).unwrap();
        for (j, p) in pts.iter().enumerate() {
            e.insert((fl.name.into(), j), p.conduction_margin_v);
        }
        let top = max_tid_shift_v(fl, vdd).unwrap();
        e.insert((format!("max_shift {}", fl.name), 0), top);
    }
    e
}

#[test]
fn every_tid_datum_is_recant_sims_conduction_sweep() {
    let all = TidSweep::committed().unwrap();
    assert_eq!(all.len(), TID_REPORT_VDDS_V.len());
    for (s, vdd) in all.iter().zip(TID_REPORT_VDDS_V) {
        let root = parse(&svg(s).unwrap()).unwrap();
        assert_eq!(root.attr("data-view"), Some("tid"));
        assert_eq!(root.attr("data-vdd").unwrap().parse::<f64>().unwrap(), vdd);
        let want = expect(vdd);
        assert_eq!(want.len(), 4 * (TID_SHIFTS_V.len() + 1));
        check(&root, &want);
        for c in root
            .find("circle")
            .into_iter()
            .filter(|c| c.attr("data-source").is_some())
        {
            let j: usize = c.attr("data-index").unwrap().parse().unwrap();
            let shift: f64 = c.attr("data-shift").unwrap().parse().unwrap();
            assert_eq!(shift.to_bits(), TID_SHIFTS_V[j].to_bits());
            let margin: f64 = c.attr("data-source").unwrap().parse().unwrap();
            let meets = (margin >= 0.0).to_string();
            assert_eq!(c.attr("data-meets"), Some(meets.as_str()));
            let hollow = c.attr("class").unwrap().starts_with('o');
            assert_eq!(hollow, margin < 0.0);
        }
    }
}

#[test]
fn the_tid_data_print_as_the_scenario_report_rows() {
    // Each flavor, printed as the #40 report prints it, is a row of the
    // report rendered from the committed tables.
    let tables = Tables::committed().unwrap();
    let report = recant_energy::scenario_report::report(&tables.inputs()).unwrap();
    for s in TidSweep::committed().unwrap() {
        let got = data(&parse(&svg(&s).unwrap()).unwrap());
        let v = |k: String, j: usize| got[&(k, j)].parse::<f64>().unwrap();
        let section = report
            .split("### Supply ")
            .find(|x| x.starts_with(&format!("`V_dd = {:.2} V`", s.vdd_v)))
            .expect("no section");
        for (fl, _, _) in &s.flavors {
            let at = |shift: f64| {
                let j = TID_SHIFTS_V.iter().position(|x| *x == shift).unwrap();
                v(fl.name.to_string(), j) * 1e3
            };
            let [a, b, c] = TID_REPORT_SHIFTS_V.map(at);
            let row = format!(
                "| {} | {} | {:.3} | {:+.1} | {a:+.1} mV | {b:+.1} mV | {c:+.1} mV |",
                fl.name,
                tag(fl),
                fl.vtn_v.max(fl.vtp_abs_v),
                v(format!("max_shift {}", fl.name), 0) * 1e3,
            );
            assert!(section.contains(&row), "the report has no row {row}");
        }
    }
}

#[test]
fn the_tid_view_is_labelled_uncalibrated_and_the_same_bytes() {
    for s in TidSweep::committed().unwrap() {
        let text = svg(&s).unwrap();
        let root = parse(&text).unwrap();
        assert_eq!(root.attr("data-calibration"), Some("UNCALIBRATED"));
        assert!(root.find("title")[0].text.contains("UNCALIBRATED"));
        let banner = root
            .find("g")
            .into_iter()
            .find(|g| g.attr("class") == Some("banner"))
            .expect("no banner");
        assert!(
            banner
                .all_text()
                .contains("⚠ UNCALIBRATED (outside the gate)")
        );
        let all = root.all_text();
        for w in [
            "SLVT [SIM]",
            "SRAM [SIM/I]",
            "conduction margin (mV)",
            "no SPICE run",
        ] {
            assert!(all.contains(w), "no {w}");
        }
        assert_eq!(text, svg(&TidSweep::at(s.vdd_v).unwrap()).unwrap());
    }
}

#[test]
fn a_broken_tid_sweep_is_refused_and_names_are_escaped() {
    let real = TidSweep::at(TID_REPORT_VDDS_V[0]).unwrap();
    assert!(real.check().is_ok());
    let mut nan = real.clone();
    nan.flavors[1].2[2].conduction_margin_v = f64::NAN;
    assert!(svg(&nan).is_err());
    let mut off = real.clone();
    off.flavors[0].2[0].conduction_margin_v += 1e-3;
    assert!(svg(&off).unwrap_err().contains("not recant_sim's"));
    let mut top = real.clone();
    top.flavors[3].1 = 0.0;
    assert!(svg(&top).is_err());
    for vdd in [0.0, -0.7, f64::INFINITY, f64::NAN] {
        let mut v = real.clone();
        v.vdd_v = vdd;
        assert!(svg(&v).is_err(), "{vdd}");
    }
    let mut empty = real.clone();
    empty.flavors.clear();
    assert!(svg(&empty).is_err());
    let mut bare = real.clone();
    bare.flavors[2].2.clear();
    assert!(svg(&bare).is_err());
    let mut twice = real.clone();
    twice.flavors[1].0.name = "SLVT";
    assert!(svg(&twice).is_err());
    let mut many = real.clone();
    while many.flavors.len() <= 8 {
        let mut f = many.flavors[0].clone();
        f.0.name = ["a", "b", "c", "d", "e"][many.flavors.len() - 4];
        many.flavors.push(f);
    }
    assert!(svg(&many).is_err());
    let raw = "<b>&\"'";
    let mut named = real.clone();
    named.flavors[0].0.name = raw;
    let text = svg(&named).unwrap();
    assert!(!text.contains(raw));
    let root = parse(&text).unwrap();
    assert!(
        root.find("g")
            .iter()
            .any(|g| g.attr("data-series") == Some(raw))
    );
    assert!(root.all_text().contains(raw));
}
