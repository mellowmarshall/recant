//! The whole page: well-formed, self-contained, every datum of every view
//! checked, and the same bytes on every render.

use recant_engine::prices::{Prices, Tables};
use recant_viz::page::html;
use recant_viz::report::{Options, Report};

use crate::expect::{self, check};
use crate::xml::parse;

#[test]
fn the_page_carries_every_view_and_every_datum() {
    let r = Report::gather(Options::default()).unwrap();
    let text = html(&r).unwrap();
    assert!(text.starts_with("<!DOCTYPE html>\n<html lang=\"en\">"));
    let root = parse(&text).unwrap();
    assert_eq!(root.name, "html");
    let prices = Prices::all(&Tables::committed().unwrap()).unwrap();
    let svgs = root.find("svg");
    let mut views = Vec::new();
    for s in &svgs {
        let view = s.attr("data-view").unwrap();
        views.push(view);
        match view {
            "clock" => check(s, &expect::clock(r.options.samples)),
            "tank" => {
                let key = s.attr("data-kernel").unwrap();
                let i = r.cases.iter().position(|c| c.key == key).unwrap();
                check(s, &expect::tank(&r.traces[i], r.options.window));
            }
            "energy" => {
                let set = s.attr("data-set").unwrap();
                let p = prices.iter().find(|p| p.name == set).unwrap();
                check(s, &expect::energy(&r.cases, p));
            }
            "sweep" => {
                let (k, w) = (
                    s.attr("data-kernel").unwrap(),
                    s.attr("data-workload").unwrap(),
                );
                check(s, &crate::sweep::expect(&r.cases, &prices, k, w));
            }
            "tid" => {
                let vdd: f64 = s.attr("data-vdd").unwrap().parse().unwrap();
                check(s, &crate::tid::expect(vdd));
            }
            "ballast" => {
                let key = s.attr("data-kernel").unwrap();
                let i = r.cases.iter().position(|c| c.key == key).unwrap();
                check(s, &crate::ballast::expect(&r.traces[i], r.options.window));
            }
            "charge" => {
                let key = s.attr("data-program").unwrap();
                let src = recant_viz::charge_run::PROGRAMS
                    .iter()
                    .find(|p| p.key == key)
                    .unwrap();
                crate::charge::check_svg(s, src, r.options.columns);
            }
            "restart" => check(s, &crate::spice::restart_expect()),
            "gate3c" => crate::spice::check_gate3c(s),
            v => panic!("unknown view {v}"),
        }
    }
    assert_eq!(views.iter().filter(|v| **v == "clock").count(), 1);
    assert_eq!(views.iter().filter(|v| **v == "tank").count(), 6);
    assert_eq!(
        views.iter().filter(|v| **v == "energy").count(),
        prices.len()
    );
    let count = |name: &str| views.iter().filter(|v| **v == name).count();
    assert_eq!((count("sweep"), count("tid"), count("ballast")), (6, 2, 6));
    assert_eq!(
        (count("charge"), count("restart"), count("gate3c")),
        (2, 1, 1)
    );
    let heads: Vec<String> = root.find("h2").iter().map(|h| h.all_text()).collect();
    assert_eq!(heads.len(), 8);
    assert_eq!(heads[6], "7 · Register charge-state map (PISA-T emulator)");
    assert_eq!(heads[7], "8 · SPICE verification records");
    let ids: Vec<&str> = root
        .find("section")
        .iter()
        .map(|s| s.attr("id").unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "clock", "tank", "energy", "sweep", "tid", "ballast", "charge", "spice"
        ]
    );
    let mixed = "stage2-10MHz CALIBRATED; stage2-1MHz UNCALIBRATED";
    assert_eq!(heads[2], format!("3 · Energy against Baseline A ({mixed})"));
    assert_eq!(
        heads[3],
        format!("4 · Operating-point sweep against Baseline A ({mixed})")
    );
    assert_eq!(heads[4], "5 · ASAP7 TID conduction sweep (UNCALIBRATED)");
    let flag = root
        .find("p")
        .into_iter()
        .find(|p| p.attr("data-calibration") == Some("UNCALIBRATED"))
        .expect("no UNCALIBRATED note");
    assert!(flag.all_text().starts_with("⚠ UNCALIBRATED"));
    let flags: Vec<String> = root
        .find("p")
        .into_iter()
        .filter(|p| p.attr("data-calibration") == Some("UNCALIBRATED"))
        .map(|p| p.all_text())
        .collect();
    assert!(
        flags
            .iter()
            .any(|f| f.contains("the figures of stage2-1MHz come"))
    );
    assert!(
        flags.iter().all(|f| !f.contains("stage2-10MHz")),
        "{flags:?}"
    );
    let assumed: Vec<String> = root
        .find("p")
        .into_iter()
        .filter(|p| p.attr("data-assumed") == Some("I"))
        .map(|p| p.all_text())
        .collect();
    assert_eq!(assumed.len(), 2, "{assumed:?}");
    assert!(assumed[0].starts_with(
        "stage2-10MHz: CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward"
    ));
    assert!(assumed[1].starts_with(
        "stage2-1MHz: UNCALIBRATED (stage2-1MHz, sim inputs; gate open); [I]: class forward"
    ));
}

#[test]
fn the_page_is_self_contained() {
    let text = html(&Report::gather(Options::default()).unwrap()).unwrap();
    let root = parse(&text).unwrap();
    for tag in ["script", "link", "img", "iframe", "object", "use", "image"] {
        assert!(root.find(tag).is_empty(), "the page has a <{tag}>");
    }
    for s in ["url(", "@import", "src=", "href="] {
        assert!(!text.contains(s), "the page has {s}");
    }
    // The only URL is the SVG namespace name, which is never fetched.
    let ns = "http://www.w3.org/2000/svg";
    let urls = text.matches("://").count();
    assert_eq!(urls, text.matches(ns).count());
}

#[test]
fn renders_of_the_same_inputs_are_the_same_bytes() {
    let o = Options {
        samples: 32,
        window: 24,
        columns: 40,
    };
    let a = Report::gather(o).unwrap();
    let b = Report::gather(o).unwrap();
    assert_eq!(html(&a).unwrap(), html(&a).unwrap());
    assert_eq!(html(&a).unwrap(), html(&b).unwrap());
    assert_ne!(
        html(&a).unwrap(),
        html(&Report::gather(Options::default()).unwrap()).unwrap()
    );
}
