use super::*;
use crate::report_validate::parse_json;
use crate::report_validate_xml::{XmlEl, parse_svg};

struct WdmArc {
    x0: f64,
    y0: f64,
    r: f64,
    s: f64,
    sweep: u8,
    x1: f64,
    y1: f64,
}

fn elements<'a>(parent: &'a XmlEl, cls: &str) -> Vec<&'a XmlEl> {
    parent
        .descendants()
        .into_iter()
        .filter(|e| e.attr("class") == Some(cls))
        .collect()
}

fn positions(e: &XmlEl) -> Vec<f64> {
    let bytes = e.attr("transform").unwrap().as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        if bytes[i] == b'-'
            && bytes
                .get(i + 1)
                .is_some_and(|b| matches!(b, b'0'..=b'9' | b'.'))
        {
            i += 1;
        }
        if matches!(bytes[i], b'0'..=b'9' | b'.') {
            while i < bytes.len() && matches!(bytes[i], b'0'..=b'9' | b'.') {
                i += 1;
            }
            let tok = std::str::from_utf8(&bytes[start..i]).unwrap();
            out.push(tok.parse::<f64>().unwrap());
        } else {
            i += 1;
        }
    }
    out
}

fn is_pos_num(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'.'))
}

fn parse_wdm_arcs(d: &str) -> Vec<WdmArc> {
    let toks: Vec<&str> = d.split(' ').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 < toks.len() {
        let Some(lx) = toks[i].strip_prefix('L') else {
            i += 1;
            continue;
        };
        let Some(ar) = toks[i + 2].strip_prefix('A') else {
            i += 1;
            continue;
        };
        let valid = is_pos_num(lx)
            && is_pos_num(toks[i + 1])
            && is_pos_num(ar)
            && is_pos_num(toks[i + 3])
            && toks[i + 4] == "0"
            && toks[i + 5] == "0"
            && matches!(toks[i + 6], "0" | "1")
            && is_pos_num(toks[i + 7])
            && is_pos_num(toks[i + 8]);
        if valid {
            out.push(WdmArc {
                x0: lx.parse().unwrap(),
                y0: toks[i + 1].parse().unwrap(),
                r: ar.parse().unwrap(),
                s: toks[i + 3].parse().unwrap(),
                sweep: toks[i + 6].parse().unwrap(),
                x1: toks[i + 7].parse().unwrap(),
                y1: toks[i + 8].parse().unwrap(),
            });
            i += 9;
        } else {
            i += 1;
        }
    }
    out
}

fn verify_outputs(die: &FullDie3d) {
    let data = parse_json(&die.json()).unwrap();
    assert_eq!(data.get("schema").as_str(), "recant.layout.full_die_3d.v1");
    assert_eq!(data.get("provenance").as_str(), "[I] UNCALIBRATED");
    assert_eq!(data.get("co_drc").as_str(), "pass");
    let sp = data.get("spatial");
    let tiers = data.get("tiers").as_arr();
    assert_eq!(tiers.len(), 2);
    assert_eq!(sp.get("tier_count").as_usize(), 2);
    let islands: BTreeSet<&str> = sp
        .get("islands")
        .as_arr()
        .iter()
        .map(|i| i.get("name").as_str())
        .collect();
    let conns = data.get("connections").as_arr();
    let links = sp.get("links").as_arr();
    assert_eq!(conns.len(), links.len());
    for (c, link) in conns.iter().zip(links) {
        assert_eq!(c.get("link").as_str(), link.get("name").as_str());
        assert!(islands.contains(c.get("source").as_str()));
        assert!(islands.contains(c.get("destination").as_str()));
    }
    let schedules = data.get("schedules").as_arr();
    let sched_names: Vec<&str> = schedules
        .iter()
        .map(|s| s.get("schedule").as_str())
        .collect();
    assert_eq!(sched_names, ["Unbalanced", "PhaseBalanced"]);
    for s in schedules {
        let sched = s.get("schedule").as_str();
        let clocks: Vec<_> = tiers
            .iter()
            .flat_map(|plane| plane.get("clocks").as_arr())
            .map(|c| c.get(sched))
            .collect();
        assert!(clocks.iter().all(|c| c.get("timing").as_str() == "pass"));
        let worst = clocks
            .iter()
            .map(|c| c.get("skew_ps").as_f64())
            .fold(f64::NEG_INFINITY, f64::max);
        let declared = s.get("worst_skew_ps").as_f64();
        assert!((declared - worst).abs() == 0.0, "{declared} != {worst}");
        assert_eq!(s.get("subcircuits").as_usize(), clocks.len() + links.len());
    }
    let root = parse_svg(&die.svg()).unwrap();
    let vb: Vec<f64> = root
        .attr("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|s| s.parse::<f64>().unwrap())
        .collect();
    assert_eq!(vb.len(), 4);
    let (w, h) = (vb[2], vb[3]);
    assert!(vb[0] == 0.0 && vb[1] == 0.0);
    let rw: f64 = root.attr("width").unwrap().parse().unwrap();
    let rh: f64 = root.attr("height").unwrap().parse().unwrap();
    assert!((w - rw).abs() == 0.0 && (h - rh).abs() == 0.0);
    let legends = elements(&root, "legend");
    assert_eq!(legends.len(), 8);
    for legend in legends {
        let pos = positions(legend);
        assert_eq!(pos.len(), 2);
        let (x, y) = (pos[0], pos[1]);
        assert!(0.0 < x && x + 280.0 < w && 16.0 < y && y < h - 8.0);
    }
    let panels = elements(&root, "tier-panel");
    let panel_tiers: Vec<Option<&str>> = panels.iter().map(|p| p.attr("data-tier")).collect();
    assert_eq!(panel_tiers, [Some("0"), Some("1")]);
    let mut right = 0.0;
    let die_w = sp.get("die_width_um").as_f64();
    let die_h = sp.get("die_height_um").as_f64();
    let hybrid_lanes: usize = links
        .iter()
        .filter(|l| l.get("kind").as_str() == "hybrid_bond")
        .map(|l| l.get("lanes").as_usize())
        .sum();
    for (t, panel) in panels.iter().enumerate() {
        let pos = positions(panel);
        assert_eq!(pos.len(), 4);
        let (x, y, k, ky) = (pos[0], pos[1], pos[2], pos[3]);
        assert!(x > right && k > 0.0 && (k + ky).abs() == 0.0);
        right = x + k * die_w;
        let top = y + ky * die_h;
        assert!(right < w && 120.0 < top && top < y && y < 620.0);
        let clocks = tiers[t].get("clocks").as_arr();
        assert_eq!(elements(panel, "core").len(), clocks.len());
        assert_eq!(elements(panel, "guard").len(), clocks.len());
        let phase_count: usize = clocks
            .iter()
            .map(|c| c.get("Unbalanced").get("phases").as_arr().len())
            .sum();
        assert_eq!(elements(panel, "clock").len(), phase_count);
        for cls in [
            "M4",
            "M5",
            "V4",
            "sync-wire",
            "serdes-p",
            "serdes-n",
            "hybrid-koz",
            "hybrid-rdl",
            "mrr-halo",
        ] {
            assert!(!elements(panel, cls).is_empty(), "{cls}");
        }
        assert_eq!(elements(panel, "hybrid-bump").len(), hybrid_lanes);
        let guides: Vec<_> = links
            .iter()
            .filter(|l| l.get("kind").as_str() == "wdm" && l.get("src").get("tier").as_usize() == t)
            .map(|l| l.get("geometry"))
            .collect();
        assert_eq!(guides.len(), 1);
        let guide = guides[0];
        let paths = elements(panel, "optical-wdm");
        assert_eq!(paths.len(), 1);
        let pts: Vec<(f64, f64)> = guide
            .get("points_um")
            .as_arr()
            .iter()
            .map(|pt| {
                let pair = pt.as_arr();
                assert_eq!(pair.len(), 2);
                (pair[0].as_f64(), pair[1].as_f64())
            })
            .collect();
        let arcs = parse_wdm_arcs(paths[0].attr("d").unwrap());
        let bend_count = guide.get("bend_count").as_usize();
        assert!(bend_count > 0);
        assert_eq!(arcs.len(), pts.len() - 2);
        assert_eq!(arcs.len(), bend_count);
        let bend_r = guide.get("bend_radius_um").as_f64();
        let unit = |d: f64| i8::from(d > 0.0) - i8::from(d < 0.0);
        for (arc, win) in arcs.iter().zip(pts.windows(3)) {
            assert!((arc.r - arc.s).abs() == 0.0 && (arc.r - bend_r).abs() == 0.0);
            let (a, (px, py), b) = (win[0], win[1], win[2]);
            let (u, v) = (unit(a.0 - px), unit(a.1 - py));
            let (p, q) = (unit(b.0 - px), unit(b.1 - py));
            assert!((arc.x0 - (px + arc.r * f64::from(u))).abs() == 0.0);
            assert!((arc.y0 - (py + arc.r * f64::from(v))).abs() == 0.0);
            assert!((arc.x1 - (px + arc.r * f64::from(p))).abs() == 0.0);
            assert!((arc.y1 - (py + arc.r * f64::from(q))).abs() == 0.0);
            assert_eq!(u * p + v * q, 0);
            assert_eq!(arc.sweep, u8::from(v * p - u * q > 0));
        }
    }
}

#[test]
fn xml_fillets_strict_json_and_replay() {
    for spec in canonical() {
        let a = assemble_full_die_3d(&spec).unwrap();
        let b = assemble_full_die_3d(&spec).unwrap();
        verify_outputs(&a);
        for (left, right) in [
            (a.json(), b.json()),
            (a.markdown(), b.markdown()),
            (a.svg(), b.svg()),
            (a.spice(Schedule::Unbalanced), b.spice(Schedule::Unbalanced)),
            (
                a.spice(Schedule::PhaseBalanced),
                b.spice(Schedule::PhaseBalanced),
            ),
        ] {
            assert!(left.contains(PROVENANCE));
            assert!(!left.contains("-0.0"));
            assert_eq!(left, right);
        }
        let md = a.markdown();
        for label in [
            "Unbalanced",
            "PhaseBalanced",
            "SyncWire",
            "SerDes",
            "OpticalWdm",
            "HybridBond",
            "Co-DRC pass",
        ] {
            assert!(md.contains(label));
        }
    }
}

#[test]
fn hostile_names_hash_full_utf8_and_escape_text() {
    let mut names = BTreeSet::new();
    for suffix in ["a-b", "a_b"] {
        let mut spec = ed2028_hetero_3d_2island();
        let text = format!(
            "{}λ<script>|&\u{0000}\n.subckt\u{2028}{suffix}",
            "🚀".repeat(13)
        );
        spec.name = text.clone();
        spec.links[0].name = text;
        spec.links[3].overrides.bend_radius_um = Some(10.125);
        let die = assemble_full_die_3d(&spec).unwrap();
        verify_outputs(&die);
        assert!(!die.markdown().contains("<script>"));
        assert!(die.svg().contains("&lt;script&gt;"));
        let schedule = Schedule::PhaseBalanced;
        for sub in validate_spice_deck(&die, schedule, &die.spice(schedule)).unwrap() {
            assert!(sub.name.is_ascii());
            assert!(names.insert(sub.name));
        }
    }
}

#[test]
fn parse_every_tree_and_both_differential_legs() {
    fn close(value: f64, expected: f64) {
        assert!(
            (value - expected).abs() < 1e-10 * expected,
            "{value} != {expected}"
        );
    }
    for spec in canonical() {
        let die = assemble_full_die_3d(&spec).unwrap();
        for schedule in Schedule::BOTH {
            let deck = die.spice(schedule);
            let mut parsed = validate_spice_deck(&die, schedule, &deck)
                .unwrap()
                .into_iter();
            for clock in die.tiers().iter().flat_map(|t| t.clocks()) {
                let sub = parsed.next().unwrap();
                let e = clock.extraction(schedule);
                close(sub.r_ohm, e.phases.iter().map(|p| p.r_ohm).sum());
                close(sub.c_ff, e.phases.iter().map(|p| p.effective_ff).sum());
                close(sub.elmore_ps, e.worst_elmore_ps);
            }
            for l in die.spatial().links() {
                let sub = parsed.next().unwrap();
                let p = &l.parasitics;
                let n = if l.spec.kind == SpatialLinkType::SerDes {
                    2.
                } else {
                    1.
                };
                close(sub.r_ohm, n * p.r_total_ohm);
                close(sub.c_ff, n * p.c_total_ff);
                close(sub.elmore_ps, p.elmore_ps);
            }
            assert!(parsed.next().is_none());
        }
    }
}

#[test]
fn reject_spice_corruption_and_stale_schedule() {
    let die = assemble_full_die_3d(&ed2028_fft_3d_4island()).unwrap();
    let schedule = Schedule::Unbalanced;
    let good = die.spice(schedule);
    let reject = |bad: String| {
        assert_ne!(bad, good);
        assert!(validate_spice_deck(&die, schedule, &bad).is_err());
    };
    assert!(validate_spice_deck(&die, Schedule::PhaseBalanced, &good).is_err());
    for (before, after) in [
        ("Rph1_0", "λ1"),
        ("ph1_n1", "🚀"),
        ("ph1 ph2", "ph1 ph1"),
        ("Cph1_tap0 ph1_n4", "Cph1_tap0 ph1_n7"),
        ("Rph1_0 ph1 ph1_n1", "Rph1_0 ph1 ph1"),
        ("Rn_0 in_n", "Rn_0 in_p"),
        ("Rs_0 in", "Rs_0 isolated"),
        ("Cph1_1b", "Cph1_1a"),
        ("Cph1_1b", "Ω"),
        (".ends ", "* missing "),
        ("1.18e1", "NaN"),
        ("1.18e1", "1.18000000000001e1"),
    ] {
        reject(good.replacen(before, after, 1));
    }
    let mut offset = 0;
    for line in good.lines() {
        if line.starts_with(".subckt ") {
            let start = offset + line.len() + 1;
            let resistor = good[start..].lines().next().unwrap();
            let (nodes, _) = resistor.rsplit_once(' ').unwrap();
            reject(format!(
                "{}{nodes} 9e3{}",
                &good[..start],
                &good[start + resistor.len()..]
            ));
        }
        offset += line.len() + 1;
    }
    let names = good
        .lines()
        .filter(|s| s.starts_with(".subckt "))
        .map(|s| s.split_whitespace().nth(1).unwrap())
        .collect::<Vec<_>>();
    reject(good.replace(names[1], names[0]));
}
