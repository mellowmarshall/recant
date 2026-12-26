//! Parse the actual standalone exports with independent standard-library readers.

use std::process::Command;

use super::benchmarks::{fft8_q15, mesh8, producer_consumer};
use super::*;
use crate::island_floorplan_report::{FloorplanReport, render_floorplan_report};
use crate::wdm_router::{PROVENANCE, route_wdm};

fn parse(report: &FloorplanReport) {
    let code = r#"
import json, math, sys, xml.etree.ElementTree as ET
def reject(value):
    raise ValueError(value)
doc = json.loads(sys.argv[1], parse_constant=reject)
root = ET.fromstring(sys.argv[2])
ns = '{http://www.w3.org/2000/svg}'
assert root.tag == ns + 'svg'
assert not list(root.iter(ns + 'script'))
assert len(list(root.iter(ns + 'polyline'))) == len(doc['links'])
markers = [e for e in root.iter(ns + 'circle') if e.get('class') == 'crossing']
assert len(markers) == doc['crossing_count'] == len(doc['crossings_um'])
assert [[int(e.get('cx')), doc['height_um'] - int(e.get('cy'))] for e in markers] == doc['crossings_um']
for key in ['core', 'guard']:
    assert sum(e.get('class') == key for e in root.iter(ns + 'rect')) == len(doc['islands'])
for link in doc['links']:
    assert math.isfinite(link['loss_db'])
    assert len(link['points_um']) == link['bends'] + 2
"#;
    let result = Command::new("python3")
        .args(["-c", code, &report.json, &report.svg])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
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
