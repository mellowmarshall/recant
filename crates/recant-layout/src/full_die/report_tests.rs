#![doc = "Round-trip the standalone reports through independent JSON and XML readers."]

use std::process::Command;

use super::benchmarks::{adder, fft8_q15, hetero_pipeline};
use super::*;

fn parse(die: &FullDie) {
    let code = r#"
import json, math, sys, xml.etree.ElementTree as ET
def reject(value):
    raise ValueError(value)
def unique(pairs):
    assert len(dict(pairs)) == len(pairs)
    return dict(pairs)
d = json.loads(sys.argv[1], parse_constant=reject, object_pairs_hook=unique)
json.dumps(d, allow_nan=False)
root = ET.fromstring(sys.argv[2])
ns = '{http://www.w3.org/2000/svg}'
assert root.tag == ns + 'svg' and not list(root.iter(ns+'script'))
def shapes(tag, kind):
    return [e for e in root.iter(ns+tag) if e.get('class') == kind]
assert d['co_drc'] == 'pass' and d['provenance'] == '[I] UNCALIBRATED'
f = d['floorplan']
assert len(d['clocks']) == len(f['islands']) == len(shapes('rect', 'core'))
assert len(shapes('rect','guard')) == len(f['islands'])
assert len(shapes('g','clock')) == sum(s['phase_count'] for s in f['islands'])
ports = [p for s in f['islands'] for p in s['ports']]
assert len(shapes('circle','mrr')) == len(ports) == len(shapes('rect','coupler'))
for ring, p in zip(shapes('circle','mrr'), ports):
    assert float(ring.get('r')) == d['mrr_keepout_um']
    assert (int(ring.get('cx')),int(ring.get('cy'))) == (p['x_um'],p['y_um'])
assert len(shapes('path','wdm')) == len(f['links'])
for path, link in zip(shapes('path','wdm'), f['links']):
    assert path.get('d').count(' A') == link['bends']
assert d['worst_loss_db'] == max(g['loss_db'] for g in f['links'])
for s,c,g in zip(f['islands'],d['clocks'],shapes('rect','core')):
    assert s['name'] == c['island']
    assert (s['x_um'],s['y_um']) == (int(g.get('x')),int(g.get('y')))
    for variant in ['Unbalanced','PhaseBalanced']:
        v = c[variant]
        assert len(v['phases']) == s['phase_count']
        assert v['worst_elmore_ps'] == max(p['elmore_ps'] for p in v['phases'])
        for p in v['phases']:
            assert math.isclose(p['wire_ff'] + p['taps']*p['tap_ff'], p['effective_ff'])
            assert p['r_ohm'] > 0 and p['elmore_ps'] > 0 and p['segments'] > 0
    assert c['PhaseBalanced']['variance_ff2'] < c['Unbalanced']['variance_ff2']
    assert c['PhaseBalanced']['skew_ps'] < c['Unbalanced']['skew_ps']
"#;
    let output = Command::new("python3")
        .args(["-c", code, &die.json(), &die.svg()])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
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
