use super::*;
use std::process::Command;

fn verify_outputs(die: &FullDie3d) {
    let code = r#"
import json, math, re, sys, xml.etree.ElementTree as ET
def unique(items):
    assert len(items) == len(dict(items))
    return dict(items)
def reject(n):
    raise ValueError(n)
def number(s):
    n = float(s)
    assert math.isfinite(n) and (n or not s.startswith('-'))
    return n
data = json.loads(sys.argv[1], object_pairs_hook=unique, parse_constant=reject,
                  parse_float=number, parse_int=number)
json.dumps(data, allow_nan=False)
assert data['schema'] == 'recant.layout.full_die_3d.v1'
assert data['provenance'] == '[I] UNCALIBRATED' and data['co_drc'] == 'pass'
sp = data['spatial']
assert len(data['tiers']) == sp['tier_count'] == 2
islands = {i['name'] for i in sp['islands']}
assert len(data['connections']) == len(sp['links'])
for c, link in zip(data['connections'], sp['links']):
    assert c['link'] == link['name']
    assert c['source'] in islands and c['destination'] in islands
assert [s['schedule'] for s in data['schedules']] == ['Unbalanced', 'PhaseBalanced']
for s in data['schedules']:
    clocks = [c[s['schedule']] for plane in data['tiers'] for c in plane['clocks']]
    assert all(c['timing'] == 'pass' for c in clocks)
    assert s['worst_skew_ps'] == max(c['skew_ps'] for c in clocks)
    assert s['subcircuits'] == len(clocks) + len(sp['links'])
root = ET.fromstring(sys.argv[2])
ns = '{http://www.w3.org/2000/svg}'
assert root.tag == ns + 'svg' and not list(root.iter(ns+'script'))
_, _, w, h = map(float, root.attrib['viewBox'].split())
assert [0.,0.,w,h] == list(map(float,root.attrib['viewBox'].split()))
assert (w,h) == (float(root.get('width')),float(root.get('height')))
def elements(parent, cls):
    return [e for e in parent.iter() if e.get('class') == cls]
def positions(e):
    return list(map(float, re.findall(r'-?[0-9.]+', e.get('transform'))))
legends = elements(root,'legend')
assert len(legends) == 8
for legend in legends:
    x,y = positions(legend)
    assert 0 < x and x + 280 < w and 16 < y < h-8
panels = elements(root,'tier-panel')
assert [p.get('data-tier') for p in panels] == ['0','1']
right = 0
for t, panel in enumerate(panels):
    x,y,k,ky = positions(panel)
    assert x > right and 0 < k == -ky
    right = x + k*sp['die_width_um']
    assert right < w and 120 < y+ky*sp['die_height_um'] < y < 620
    clocks = data['tiers'][t]['clocks']
    assert len(elements(panel,'core')) == len(elements(panel,'guard')) == len(clocks)
    assert len(elements(panel,'clock')) == sum(len(c['Unbalanced']['phases']) for c in clocks)
    for cls in ['M4','M5','V4','sync-wire','serdes-p','serdes-n','hybrid-koz','hybrid-rdl','mrr-halo']:
        assert elements(panel,cls), cls
    assert len(elements(panel,'hybrid-bump')) == sum(l['lanes'] for l in sp['links'] if l['kind']=='hybrid_bond')
    guide, = [l['geometry'] for l in sp['links'] if l['kind']=='wdm' and l['src']['tier']==t]
    path, = elements(panel,'optical-wdm')
    pts = guide['points_um']
    arcs = re.findall(r'L([0-9.]+) ([0-9.]+) A([0-9.]+) ([0-9.]+) 0 0 ([01]) ([0-9.]+) ([0-9.]+)',path.get('d'))
    assert len(arcs) == len(pts)-2 == guide['bend_count'] > 0
    for arc, a, (x,y), b in zip(arcs, pts, pts[1:], pts[2:]):
        x0,y0,r,s,sweep,x1,y1 = map(float,arc)
        assert r == s == guide['bend_radius_um']
        def unit(d):
            return (d>0)-(d<0)
        u,v = unit(a[0]-x),unit(a[1]-y)
        p,q = unit(b[0]-x),unit(b[1]-y)
        assert (x0,y0,x1,y1) == (x+r*u,y+r*v,x+r*p,y+r*q)
        assert u*p+v*q == 0 and sweep == (v*p-u*q>0)
"#;
    let status = Command::new("python3")
        .args(["-B", "-c", code, &die.json(), &die.svg()])
        .status()
        .unwrap();
    assert!(status.success());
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
