#![doc = "Independent RFC 8259 JSON, XML/SVG, and escaped Markdown round-trip tests."]

use super::benchmarks::{edition_2028_3d_stack, four_link_minimal};
use super::*;
use crate::report_validate::parse_json;
use crate::report_validate_xml::parse_svg;

fn verify_json_and_svg(assembly: &SpatialLinkAssembly) {
    let jtxt = assembly.json();
    let stxt = assembly.svg();
    assert!(!jtxt.contains("-0.0") && !stxt.contains("-0.0"));
    let d = parse_json(&jtxt).unwrap();
    assert_eq!(d.get("schema").as_str(), "recant.layout.spatial_links.v1");
    assert_eq!(d.get("provenance").as_str(), "[I] UNCALIBRATED");
    assert_eq!(d.get("co_drc").as_str(), "pass");
    let summary = d.get("summary").as_arr();
    assert_eq!(summary.len(), 4);
    let total: usize = summary.iter().map(|s| s.get("count").as_usize()).sum();
    assert_eq!(total, d.get("links").as_arr().len());
    let root = parse_svg(&stxt).unwrap();
    let all = root.descendants();
    assert_eq!(
        all.iter()
            .filter(|e| e.name == "g" && e.attr("class") == Some("tier-panel"))
            .count(),
        d.get("tier_count").as_usize()
    );
    assert_eq!(
        all.iter()
            .filter(|e| e.name == "rect" && e.attr("class") == Some("island"))
            .count(),
        d.get("islands").as_arr().len()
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
