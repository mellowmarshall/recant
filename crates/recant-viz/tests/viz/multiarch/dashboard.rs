//! Cross-check XML and strict JSON with independent standard-library parsers.

use std::io::Write;
use std::process::{Command, Stdio};

use recant_sim::tank_transient::ClockFamily;
use recant_viz::gals_wdm_svg::{GalsTimeline, render_gals_wdm_svg};
use recant_viz::multiarch_dashboard::MultiarchDashboard;
use recant_viz::tank_transient_svg::render_tank_transient_svg;
use recant_viz::yield_hybrid_svg::render_yield_hybrid_svg;

use super::fixtures::*;
use crate::xml::parse;

pub(super) fn strict(document: &str, summary: &str) {
    let script = r#"
import json, math, re, sys
from xml.etree import ElementTree as ET

def reject(token):
    raise ValueError(token)

def unique(pairs):
    assert len(pairs) == len(dict(pairs))
    return dict(pairs)

def same(a, b):
    assert math.isfinite(float(a)) and float(a).hex() == float(b).hex(), (a, b)

doc, raw = sys.stdin.buffer.read().decode().split('\0')
root = ET.fromstring(doc)
if not raw:
    assert root.tag == '{http://www.w3.org/2000/svg}svg'
    sys.exit(0)
assert root.find('.//template').text == raw
data = json.loads(raw, parse_constant=reject, object_pairs_hook=unique)
assert data['schema'] == 'recant.viz.multiarch.v1'
assert data['provenance'] == '[I] UNCALIBRATED'
gals, tank, hybrid = [ET.fromstring(s) for s in re.findall(r'<svg .*?</svg>', doc, re.S)]
runs = gals.findall('.//*[@data-run]')
assert len(runs) == len(data['gals']['rows'])
assert data['exact_parity'] == bool(runs)
for row, info in zip(runs, data['gals']['rows']):
    assert int(row.get('data-elapsed-ps')) == info['elapsed_ps']
    for link, values in zip(row.findall('.//*[@data-words]'), info['links'], strict=True):
        same(link.get('data-source'), values['energy_pj'])
        assert int(link.get('data-words')) == values['words']
        same(link.get('data-peak-lane-utilization'), values['peak_lane_utilization'])
ledger = tank.find('.//*[@data-loaded-q]')
for k in ['effective_eta', 'loaded_q', 'peak_voltage_droop_v', 'energy_balance_rel_err', 'max_phase_skew_s']:
    same(ledger.get('data-' + k.replace('_', '-')), data['tank']['overall'][k])
if data['charge_residual_c'] is None:
    assert ledger.get('data-charge-residual-c') == 'null'
else:
    same(ledger.get('data-charge-residual-c'), data['charge_residual_c'])
banks = {}
for row in data['samples']:
    banks.setdefault(row[0], []).append(row)
for group in tank.findall('.//*[@data-phase]'):
    for point in group:
        if 'data-source' not in point.attrib:
            continue
        sample = banks[int(group.get('data-phase'))][int(point.get('data-index'))]
        same(point.get('data-time-s'), sample[2])
        col = {'voltage': 3, 'current': 4, 'jitter': 5}[point.get('data-series').split('-')[0]]
        same(point.get('data-source'), sample[col])
for point in hybrid.findall('.//*[@data-yield-99]'):
    corner = data['yield'][int(point.get('data-index'))]
    same(point.get('data-loss-db'), corner['loss_db'])
    same(point.get('data-sigma-phase-rad'), corner['sigma_phase_rad'])
    policy = corner[point.get('data-series').split('-')[1]]
    same(point.get('data-source'), policy['yield_95'])
    same(point.get('data-yield-99'), policy['yield_99'])
    same(point.get('data-yield-90'), policy['yield_90'])
    same(point.get('data-energy-per-op-j'), policy['energy_per_op_j'])
best = data['hybrid']['optimal_hybrid']
assert [e.get('data-domain') for e in hybrid.findall('.//*[@data-domain]')] == best['assignment']
assert len(hybrid.findall('.//*[@data-eoe]')) == best['eoe_crossings']
cost = hybrid.find(".//*[@data-placement='DP optimum']")
same(cost.get('data-source'), best['total_energy_j'])
same(cost.get('data-latency-s'), best['total_latency_s'])
"#;
    let mut child = Command::new("python3")
        .args(["-I", "-B", "-c", script])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    write!(child.stdin.take().unwrap(), "{document}\0{summary}").unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn dashboard_round_trip() {
    let demo = fft();
    let timeline = GalsTimeline::capture(&demo, &modes(), BUDGET).unwrap();
    let (tank, samples) = burst(ClockFamily::S2lal, 2);
    let yields = sweep();
    let partition = partition(false);
    let d = MultiarchDashboard {
        timeline: &timeline,
        tank: &tank,
        samples: &samples,
        yields: &yields,
        partition: &partition,
    };
    let result = d.render().unwrap();
    assert_eq!(result, d.render().unwrap());
    assert!(result.html.starts_with("<!DOCTYPE html>"));
    assert_eq!(parse(&result.html).unwrap().find("svg").len(), 3);
    for svg in [
        render_gals_wdm_svg(&timeline),
        render_tank_transient_svg(&tank, &samples).unwrap(),
        render_yield_hybrid_svg(&yields, &partition).unwrap(),
    ] {
        assert!(result.html.contains(&svg));
    }
    strict(&result.html, &result.json);
    for original in [
        timeline.report().to_json(),
        tank.to_json(),
        partition.to_json(),
    ] {
        assert!(result.json.contains(original.trim()));
    }
    assert!(!result.html.contains("src=") && !result.html.contains("href="));
    assert!(!result.html.contains("<script"));
    assert!(result.html.contains("[I] UNCALIBRATED"));
}

#[test]
fn hostile_labels_and_empty_traces() {
    let demo = fft();
    let mut mode = modes()[2].clone();
    mode.name = HOSTILE.into();
    let (tank, _) = burst(ClockFamily::Lal2, 1);
    let mut partition = partition(true);
    partition.spec.stages[0].name = HOSTILE.into();
    partition.stage2_label = (0u8..=31).map(char::from).collect();
    for selection in [std::slice::from_ref(&mode), &[]] {
        let timeline = GalsTimeline::capture(&demo, selection, BUDGET).unwrap();
        let d = MultiarchDashboard {
            timeline: &timeline,
            tank: &tank,
            samples: &[],
            yields: &[],
            partition: &partition,
        };
        let result = d.render().unwrap();
        strict(&result.html, &result.json);
        assert!(result.html.contains("&lt;&gt;&amp;&quot;&#39;��"));
        assert!(!result.html.contains("<script"));
        assert!(result.json.contains(r"\u003c\u003e\u0026"));
        assert!(result.json.contains(r"\u0000\u001b"));
        assert!(!result.json.contains(['<', '>', '&', '\0', '\x1b']));
        assert_eq!(result.html.contains("Exact parity"), !selection.is_empty());
        assert!(result.html.contains("No transient samples"));
        assert!(result.html.contains("No fabrication corners"));
    }
}
