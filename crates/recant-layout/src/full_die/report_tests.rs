#![doc = "Round-trip the standalone reports through independent JSON and XML readers."]

use super::benchmarks::{adder, fft8_q15, hetero_pipeline};
use super::*;
use crate::report_validate::parse_json;
use crate::report_validate_xml::parse_svg;

fn parse(die: &FullDie) {
    let d = parse_json(&die.json()).unwrap();
    let root = parse_svg(&die.svg()).unwrap();
    let all = root.descendants();
    let shapes = |tag: &str, kind: &str| -> Vec<_> {
        all.iter()
            .copied()
            .filter(|e| e.name == tag && e.attr("class") == Some(kind))
            .collect()
    };
    assert_eq!(d.get("co_drc").as_str(), "pass");
    assert_eq!(d.get("provenance").as_str(), "[I] UNCALIBRATED");
    let f = d.get("floorplan");
    let clocks = d.get("clocks").as_arr();
    let islands = f.get("islands").as_arr();
    let cores = shapes("rect", "core");
    assert_eq!(clocks.len(), islands.len());
    assert_eq!(islands.len(), cores.len());
    assert_eq!(shapes("rect", "guard").len(), islands.len());
    let phase_total: usize = islands
        .iter()
        .map(|s| s.get("phase_count").as_usize())
        .sum();
    assert_eq!(shapes("g", "clock").len(), phase_total);
    let ports: Vec<_> = islands
        .iter()
        .flat_map(|s| s.get("ports").as_arr())
        .collect();
    let mrrs = shapes("circle", "mrr");
    assert_eq!(mrrs.len(), ports.len());
    assert_eq!(ports.len(), shapes("rect", "coupler").len());
    let keepout = d.get("mrr_keepout_um").as_f64();
    for (ring, p) in mrrs.iter().zip(&ports) {
        let r: f64 = ring.attr("r").unwrap().parse().unwrap();
        assert!((r - keepout).abs() == 0.0, "{r} != {keepout}");
        let cx: usize = ring.attr("cx").unwrap().parse().unwrap();
        let cy: usize = ring.attr("cy").unwrap().parse().unwrap();
        assert_eq!(
            (cx, cy),
            (p.get("x_um").as_usize(), p.get("y_um").as_usize())
        );
    }
    let wdm = shapes("path", "wdm");
    let links = f.get("links").as_arr();
    assert_eq!(wdm.len(), links.len());
    for (path, link) in wdm.iter().zip(links) {
        assert_eq!(
            path.attr("d").unwrap().matches(" A").count(),
            link.get("bends").as_usize()
        );
    }
    let max_loss = links
        .iter()
        .map(|g| g.get("loss_db").as_f64())
        .fold(f64::NEG_INFINITY, f64::max);
    let worst = d.get("worst_loss_db").as_f64();
    assert!((worst - max_loss).abs() == 0.0, "{worst} != {max_loss}");
    for ((s, c), g) in islands.iter().zip(clocks).zip(&cores) {
        assert_eq!(s.get("name").as_str(), c.get("island").as_str());
        let gx: usize = g.attr("x").unwrap().parse().unwrap();
        let gy: usize = g.attr("y").unwrap().parse().unwrap();
        assert_eq!(
            (s.get("x_um").as_usize(), s.get("y_um").as_usize()),
            (gx, gy)
        );
        for variant in ["Unbalanced", "PhaseBalanced"] {
            let v = c.get(variant);
            let phases = v.get("phases").as_arr();
            assert_eq!(phases.len(), s.get("phase_count").as_usize());
            let max_elmore = phases
                .iter()
                .map(|p| p.get("elmore_ps").as_f64())
                .fold(f64::NEG_INFINITY, f64::max);
            let worst_elmore = v.get("worst_elmore_ps").as_f64();
            assert!(
                (worst_elmore - max_elmore).abs() == 0.0,
                "{worst_elmore} != {max_elmore}"
            );
            for p in phases {
                let lhs =
                    p.get("wire_ff").as_f64() + p.get("taps").as_f64() * p.get("tap_ff").as_f64();
                let rhs = p.get("effective_ff").as_f64();
                assert!(
                    (lhs - rhs).abs() <= 1e-9 * lhs.abs().max(rhs.abs()),
                    "{lhs} vs {rhs}"
                );
                assert!(p.get("r_ohm").as_f64() > 0.0);
                assert!(p.get("elmore_ps").as_f64() > 0.0);
                assert!(p.get("segments").as_usize() > 0);
            }
        }
        assert!(
            c.get("PhaseBalanced").get("variance_ff2").as_f64()
                < c.get("Unbalanced").get("variance_ff2").as_f64()
        );
        assert!(
            c.get("PhaseBalanced").get("skew_ps").as_f64()
                < c.get("Unbalanced").get("skew_ps").as_f64()
        );
    }
}

#[test]
fn strict_deterministic_exports() {
    for spec in [adder(), fft8_q15(), hetero_pipeline()] {
        let a = assemble_full_die(&spec).unwrap();
        let b = assemble_full_die(&spec).unwrap();
        parse(&a);
        for (first, second) in [
            (a.json(), b.json()),
            (a.markdown(), b.markdown()),
            (a.svg(), b.svg()),
        ] {
            assert_eq!(first, second);
            assert!(first.contains("[I] UNCALIBRATED"));
            assert!(!first.contains("-0.0"));
        }
        for layer in ["M4", "M5", "V4"] {
            assert!(a.svg().contains(&format!("class=\"{layer}\"")));
        }
        assert!(a.markdown().contains("PhaseBalanced | 0.0 | 0.0 |"));
    }
}

#[test]
fn hostile_names_stay_in_their_cells() {
    let mut spec = adder();
    let name = "<script>|`&\"'\\</script>";
    spec.design.name = name;
    spec.design.islands[0].name = name.into();
    let old = spec.profiles.remove("low").unwrap();
    spec.profiles.insert(name.into(), old);
    spec.design.links[0].tx.island = name.into();
    spec.design.links[0].name = format!("{name}\n\r\u{0000}\u{2028}\u{fffe}");
    let die = assemble_full_die(&spec).unwrap();
    parse(&die);
    assert!(die.svg().contains("&lt;script&gt;"));
    assert!(die.json().contains(r"\u003cscript\u003e"));
    assert!(die.json().contains(r"\u0000"));
    let md = die.markdown();
    assert!(md.contains("&#60;script&#62;&#124;&#96;&#38;"));
    assert!(md.contains("U+000AU+000DU+0000U+2028"));
    assert!(!md.contains(['<', '>', '`', '\r', '\0']));
    assert!(
        md.lines()
            .filter(|s| s.starts_with('|'))
            .all(|s| matches!(s.matches('|').count(), 6 | 8 | 9))
    );
    assert!(!die.spice(Schedule::Unbalanced).contains("<script>"));
}

#[test]
fn svg_validator_rejects_malformed_and_forbidden_xml() {
    let ns = "xmlns=\"http://www.w3.org/2000/svg\"";
    for bad in [
        format!("<svg {ns}>\0</svg>"),
        format!("<svg {ns}>\x01</svg>"),
        format!("<svg {ns}>\u{fffe}</svg>"),
        format!("<svg {ns}>\u{ffff}</svg>"),
        format!("<svg {ns}>&#0;</svg>"),
        format!("<svg {ns}>&#x0;</svg>"),
        format!("<svg {ns}>&#1;</svg>"),
        format!("<svg {ns}>&#xFFFF;</svg>"),
        format!("<svg {ns} a=\"1\" a=\"2\"/>"),
        format!("<svg {ns} a=\"1\"b=\"2\"/>"),
        format!("<svg {ns} a=1/>"),
        format!("<svg {ns}><g></svg>"),
        format!("<svg {ns}><!-- -- --></svg>"),
        format!("<svg {ns}><!-- unterminated"),
        format!("<svg {ns}><![CDATA[unterminated"),
        format!("<svg {ns}>]]></svg>"),
        format!("<svg {ns}><?pi unterminated"),
        format!("<svg {ns}/>junk"),
    ] {
        assert!(parse_svg(&bad).is_err(), "accepted {bad:?}");
    }
    assert!(parse_svg(&format!("<svg {ns} a='1' b=\"&#39;&amp;\"/>")).is_ok());
}
