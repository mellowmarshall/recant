#![doc = "Independent RFC 8259 JSON, XML/SVG, and escaped Markdown round-trip tests."]

use std::process::Command;

use super::benchmarks::{edition_2028_3d_stack, four_link_minimal};
use super::*;

fn verify_json_and_svg(assembly: &SpatialLinkAssembly) {
    let code = r#"
import json, sys, xml.etree.ElementTree as ET
def reject(val):
    raise ValueError(val)
def unique(pairs):
    assert len(dict(pairs)) == len(pairs)
    return dict(pairs)
jtxt = sys.argv[1]
stxt = sys.argv[2]
assert "-0.0" not in jtxt and "-0.0" not in stxt
d = json.loads(jtxt, parse_constant=reject, object_pairs_hook=unique)
json.dumps(d, allow_nan=False)
assert d["schema"] == "recant.layout.spatial_links.v1"
assert d["provenance"] == "[I] UNCALIBRATED"
assert d["co_drc"] == "pass"
assert len(d["summary"]) == 4
assert sum(s["count"] for s in d["summary"]) == len(d["links"])
root = ET.fromstring(stxt)
ns = "{http://www.w3.org/2000/svg}"
assert root.tag == ns + "svg"
assert not list(root.iter(ns + "script"))
panels = [e for e in root.iter(ns + "g") if e.get("class") == "tier-panel"]
assert len(panels) == d["tier_count"]
islands = [e for e in root.iter(ns + "rect") if e.get("class") == "island"]
assert len(islands) == len(d["islands"])
"#;
    let out = Command::new("python3")
        .args(["-B", "-c", code, &assembly.json(), &assembly.svg()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn deterministic_strict_json_markdown_and_svg() {
    for spec in [four_link_minimal(), edition_2028_3d_stack()] {
        let a = route_spatial_links(&spec).unwrap();
        let b = route_spatial_links(&spec).unwrap();
        verify_json_and_svg(&a);
        for (x, y) in [
            (a.json(), b.json()),
            (a.markdown(), b.markdown()),
            (a.svg(), b.svg()),
            (a.spice(), b.spice()),
        ] {
            assert_eq!(x, y);
            assert!(x.contains("[I] UNCALIBRATED"));
            assert!(!x.contains("-0.0"));
        }
    }
}

#[test]
fn hostile_names_are_escaped_across_all_outputs() {
    let mut spec = four_link_minimal();
    let hostile = "<script>|`&\"'\\\n\r\u{0000}\u{2028}";
    spec.name = hostile.into();
    spec.islands[0].name = hostile.into();
    spec.links[0].name = hostile.into();
    let assembly = route_spatial_links(&spec).unwrap();
    verify_json_and_svg(&assembly);
    assert!(assembly.svg().contains("&lt;script&gt;"));
    assert!(assembly.json().contains(r"\u003cscript\u003e"));
    let md = assembly.markdown();
    assert!(md.contains("&#60;script&#62;&#124;&#96;&#38;"));
    assert!(!md.contains(['<', '>', '`', '\r', '\0', '\u{2028}']));
    assert!(
        md.lines()
            .filter(|l| l.starts_with('|'))
            .all(|l| matches!(l.matches('|').count(), 7..=9))
    );
    let spice = assembly.spice();
    assert!(!spice.contains("<script>"));
    validate_spice_deck(&spice, 4).unwrap();
}

#[test]
fn exact_quarter_turn_fillets_in_all_eight_orientations() {
    let svg = route_spatial_links(&edition_2028_3d_stack()).unwrap().svg();
    assert!(svg.contains(
        r#"d="M400.00 560.00 L810.00 560.00 A10.00 10.00 0 0 1 820.00 570.00 L820.00 820.00""#
    ));
    assert_eq!(svg.matches(r#"<circle class="crossing""#).count(), 1);
    let left = (10.0, 50.0);
    let right = (90.0, 50.0);
    let top = (50.0, 10.0);
    let bottom = (50.0, 90.0);
    for (a, b, entry, sweep, exit) in [
        (left, top, "40.00 50.00", 0, "50.00 40.00"),
        (left, bottom, "40.00 50.00", 1, "50.00 60.00"),
        (right, top, "60.00 50.00", 1, "50.00 40.00"),
        (right, bottom, "60.00 50.00", 0, "50.00 60.00"),
        (top, left, "50.00 40.00", 1, "40.00 50.00"),
        (top, right, "50.00 40.00", 0, "60.00 50.00"),
        (bottom, left, "50.00 60.00", 0, "40.00 50.00"),
        (bottom, right, "50.00 60.00", 1, "60.00 50.00"),
    ] {
        let path = svg::polyline_d(&[a, (50.0, 50.0), b], 10.0);
        assert!(
            path.contains(&format!(" L{entry} A10.00 10.00 0 0 {sweep} {exit} L")),
            "{path}"
        );
    }
}

#[test]
fn single_tier_legend_and_signed_zero_are_safe() {
    let mut spec = four_link_minimal();
    spec.rules.tier_count = 1;
    spec.links.remove(1);
    spec.islands.truncate(1);
    spec.links[0].src.x_um = -0.0;
    let assembly = route_spatial_links(&spec).unwrap();
    verify_json_and_svg(&assembly);
    assert!(assembly.svg().contains(r#"viewBox="0 0 1100.0 "#));
    assert_eq!(report::fixed(-0.005, 2), "0.00");
    assert_eq!(report::fixed(-0.006, 2), "-0.01");
}

#[test]
fn lateral_rdl_exported_only_on_source_tier() {
    let mut spec = four_link_minimal();
    spec.links[1].src = TierCoord::new(1, 140.0, 420.0);
    spec.links[1].dst.tier = 0;
    let assembly = route_spatial_links(&spec).unwrap();
    verify_json_and_svg(&assembly);
    assert!(
        assembly
            .json()
            .contains(r#""rdl_points_um":[[140,420],[160,420],[160,400]]"#)
    );
    let svg = assembly.svg();
    let (t0, t1) = svg.split_once(r#"data-tier="1""#).unwrap();
    assert!(!t0.contains(r#"class="hybrid-rdl""#));
    assert!(
        t1.contains(r#"<path class="hybrid-rdl" d="M140.00 420.00 L160.00 420.00 L160.00 400.00""#)
    );
}
