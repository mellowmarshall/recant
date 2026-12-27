//! Parse the actual standalone exports with independent standard-library readers.

use super::benchmarks::{fft8_q15, mesh8, producer_consumer};
use super::*;
use crate::island_floorplan_report::{FloorplanReport, render_floorplan_report};
use crate::report_validate::parse_json;
use crate::report_validate_xml::parse_svg;
use crate::wdm_router::{PROVENANCE, route_wdm};

fn parse(report: &FloorplanReport) {
    let doc = parse_json(&report.json).unwrap();
    let root = parse_svg(&report.svg).unwrap();
    let all = root.descendants();
    let links = doc.get("links").as_arr();
    assert_eq!(
        all.iter().filter(|e| e.name == "polyline").count(),
        links.len()
    );
    let markers: Vec<_> = all
        .iter()
        .copied()
        .filter(|e| e.name == "circle" && e.attr("class") == Some("crossing"))
        .collect();
    let crossings = doc.get("crossings_um").as_arr();
    assert_eq!(markers.len(), doc.get("crossing_count").as_usize());
    assert_eq!(markers.len(), crossings.len());
    let h = doc.get("height_um").as_usize() as i64;
    let actual: Vec<[i64; 2]> = markers
        .iter()
        .map(|e| {
            let cx: i64 = e.attr("cx").unwrap().parse().unwrap();
            let cy: i64 = e.attr("cy").unwrap().parse().unwrap();
            [cx, h - cy]
        })
        .collect();
    let expected: Vec<[i64; 2]> = crossings
        .iter()
        .map(|pt| {
            let pair = pt.as_arr();
            assert_eq!(pair.len(), 2);
            [pair[0].as_usize() as i64, pair[1].as_usize() as i64]
        })
        .collect();
    assert_eq!(actual, expected);
    let islands = doc.get("islands").as_arr().len();
    for key in ["core", "guard"] {
        assert_eq!(
            all.iter()
                .filter(|e| e.name == "rect" && e.attr("class") == Some(key))
                .count(),
            islands
        );
    }
    for link in links {
        assert!(link.get("loss_db").as_f64().is_finite());
        assert_eq!(
            link.get("points_um").as_arr().len(),
            link.get("bends").as_usize() + 2
        );
    }
}

#[test]
fn strict_standalone_reports() {
    for b in [producer_consumer(), fft8_q15(), mesh8()] {
        let die = place_islands(&b.islands, b.columns, Default::default()).unwrap();
        let bus = route_wdm(&die, &b.links).unwrap();
        let report = render_floorplan_report(b.name, &die, &bus).unwrap();
        assert_eq!(render_floorplan_report(b.name, &die, &bus).unwrap(), report);
        for output in [&report.svg, &report.json, &report.markdown] {
            assert!(output.contains(PROVENANCE));
        }
        for marker in [
            "class=\"guard\"",
            "class=\"core\"",
            "H-tree",
            "Skew",
            "µm",
            "class=\"wdm\"",
        ] {
            assert!(report.svg.contains(marker));
        }
        parse(&report);
    }
}

#[test]
fn escapes_hostile_labels() {
    let mut b = producer_consumer();
    let hostile = "<script>&\"'|\u{60}\\</script>";
    let controls = (0..=31).map(char::from).collect::<String>() + "\u{7f}\u{fffe}\u{ffff}";
    let name = format!("{hostile}{controls}");
    b.islands[0].name = hostile.into();
    b.links[0].tx.island = hostile.into();
    b.links[1].rx.island = hostile.into();
    b.islands[1].ports[0].name = name.clone();
    b.links[0].rx.port = name.clone();
    b.links[1].name = name.clone();
    let die = place_islands(&b.islands, b.columns, Default::default()).unwrap();
    let bus = route_wdm(&die, &b.links).unwrap();
    let report = render_floorplan_report(&name, &die, &bus).unwrap();
    assert!(report.svg.contains("&lt;script&gt;&amp;&quot;&#39;"));
    assert!(!report.svg.contains("<script"));
    assert!(report.json.contains(r"\u003cscript\u003e\u0026"));
    assert!(report.json.contains(r"\u0000"));
    let md = &report.markdown;
    assert!(md.contains("&#60;script&#62;&#38;"));
    assert!(md.contains("&#124;&#96;"));
    assert!(md.contains("U+000DU+000E"));
    assert!(md.contains("U+007F"));
    assert!(!md.contains(['<', '>', '\u{60}']));
    assert!(!md.chars().any(|ch| ch.is_control() && ch != '\n'));
    assert!(md.lines().next().unwrap().ends_with('\u{ffff}'));
    parse(&report);
}

#[test]
fn nonfinite_or_stale_extraction_fails_closed() {
    let b = producer_consumer();
    let mut die = place_islands(&b.islands, b.columns, Default::default()).unwrap();
    let mut bus = route_wdm(&die, &b.links).unwrap();
    let metrics = bus.links[0].metrics;
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.3] {
        bus.links[0].metrics.loss_db = value;
        assert!(render_floorplan_report("bad", &die, &bus).is_err());
    }
    bus.links[0].metrics = metrics;
    die.islands[0].clock.skew_s = f64::NAN;
    assert!(render_floorplan_report("bad", &die, &bus).is_err());
    die.rules.coupler_loss_db = f64::MAX;
    assert!(route_wdm(&die, &b.links).is_err());
}
