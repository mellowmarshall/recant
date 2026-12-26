#![doc = "Check source values, geometry, provenance and the embedded telemetry independently."]

mod guards;

use std::io::Write;
use std::process::{Command, Stdio};

use recant_viz::signoff_dashboard::{SignoffDashboard, SignoffOutput};
use recant_viz::sobol_tornado_svg::{ARCHITECTURES, render_sobol_tornado_svg};
use recant_viz::thermal_bifurcation_svg::{Stability, render_thermal_bifurcation_svg};

use crate::expect::{Expect, check};
use crate::xml::{El, parse};

fn svg(doc: &str) -> El {
    let root = parse(doc).unwrap();
    assert_eq!(root.name, "svg");
    assert_eq!(root.attr("data-provenance"), Some("[I] UNCALIBRATED"));
    assert!(
        root.find("text")
            .iter()
            .any(|el| el.text == "[I] UNCALIBRATED")
    );
    root
}

fn value(el: &El, key: &str) -> f64 {
    el.attr(key).unwrap().parse().unwrap()
}

#[test]
fn paired_bars_match_ranked_inputs_and_common_scale() {
    let rows = SignoffDashboard::demo().workloads;
    let root = svg(&render_sobol_tornado_svg(&rows).unwrap());
    let mut want = Expect::new();
    let mut bars = root
        .find("rect")
        .into_iter()
        .filter(|el| el.attr("data-factor").is_some());
    for (i, w) in rows.iter().enumerate() {
        let mut factors = w.factors.clone();
        factors.sort_by(|a, b| b.s_ti.partial_cmp(&a.s_ti).unwrap());
        for (j, f) in factors.iter().enumerate() {
            for (series, v, height) in [("s-ti", f.s_ti, 18.0), ("s-i", f.s_i, 8.0)] {
                want.insert((format!("{series}-{i}"), j), v);
                let bar = bars.next().unwrap();
                assert_eq!(bar.attr("data-factor"), Some(f.factor.label()));
                assert_eq!(value(bar, "height"), height);
                assert_eq!(value(bar, "x"), 96.0);
                assert!((value(bar, "width") - v * 448.0).abs() < 0.0051);
            }
        }
        for (j, rate) in w.win_rates.iter().enumerate() {
            want.insert((format!("win-rate-{j}"), i), *rate);
        }
    }
    assert!(bars.next().is_none());
    for (j, rate) in [0.2, 0.0, 0.0, 0.8, 0.0].into_iter().enumerate() {
        want.insert((format!("win-rate-{j}"), 5), rate);
    }
    check(&root, &want);
}

#[test]
fn stacked_shares_and_ties_have_canonical_geometry() {
    let mut rows = SignoffDashboard::demo().workloads;
    rows.truncate(1);
    rows[0].win_rates = [0.125, 0.25, 0.375, 0.25, 0.0];
    for f in &mut rows[0].factors {
        f.s_ti = 0.75;
        f.s_i = 0.25;
    }
    rows[0].factors.reverse();
    let root = svg(&render_sobol_tornado_svg(&rows).unwrap());
    let rects = root.find("rect");
    let mut x = 182.0;
    for (j, el) in rects
        .iter()
        .filter(|e| e.attr("data-index") == Some("0") && e.attr("data-architecture").is_some())
        .enumerate()
    {
        let width = 592.0 * rows[0].win_rates[j];
        assert_eq!(el.attr("data-architecture"), Some(ARCHITECTURES[j]));
        assert_eq!(value(el, "x"), x);
        assert_eq!(value(el, "width"), width);
        x += width;
    }
    assert_eq!(x, 774.0);
    let names: Vec<_> = rects
        .iter()
        .filter(|el| el.attr("data-series") == Some("s-ti-0"))
        .map(|el| {
            assert_eq!(value(el, "width"), 168.0);
            el.attr("data-factor").unwrap()
        })
        .collect();
    assert_eq!(
        names,
        ["Process", "V_DD", "Temperature", "Tank Q", "Optical Loss"]
    );
}

#[test]
fn equilibrium_lines_exclude_the_failed_solve_and_keep_exact_margins() {
    let data = SignoffDashboard::demo().thermal;
    let root = svg(&render_thermal_bifurcation_svg(&data).unwrap());
    let mut want = Expect::new();
    want.insert(("t-max".into(), 0), 450.0);
    want.insert(("gain-limit".into(), 0), 1.0);
    for i in 0..2 {
        want.insert(("r-crit".into(), i), 9.665);
        want.insert(("r-nominal".into(), i), 8.0);
    }
    let lines = root.find("polyline");
    assert_eq!(lines.len(), 8);
    let mut dots = root
        .find("circle")
        .into_iter()
        .filter(|n| n.attr("data-tiers").is_some());
    for (panel, series) in ["junction-k", "gain"].iter().enumerate() {
        for (i, curve) in data.curves.iter().enumerate() {
            let mut stable = Vec::new();
            for (j, p) in curve.points.iter().enumerate() {
                let v = if panel == 0 {
                    p.junction_k
                } else {
                    p.loop_gain
                };
                want.insert((format!("{series}-{}", curve.tiers), j), v);
                let dot = dots.next().unwrap();
                assert_eq!(value(dot, "data-r-th-k-per-w"), p.r_th_k_per_w);
                assert_eq!(value(dot, "data-tiers"), f64::from(curve.tiers));
                if p.state == Stability::Stable {
                    assert_eq!(dot.attr("data-state"), Some("Stable"));
                    stable.push(format!(
                        "{},{}",
                        dot.attr("cx").unwrap(),
                        dot.attr("cy").unwrap()
                    ));
                } else {
                    assert_eq!(dot.attr("data-state"), Some("ThermalRunaway"));
                    assert!(dot.attr("class").unwrap().starts_with('o'));
                }
                if p.r_th_k_per_w == 8.0 {
                    assert_eq!(value(dot, "r"), 5.0);
                    want.insert(("stability-margin".into(), i), 1.0 - p.loop_gain);
                }
            }
            assert_eq!(
                lines[panel * 4 + i].attr("points").unwrap(),
                stable.join(" ")
            );
        }
    }
    assert!(dots.next().is_none());
    check(&root, &want);
    let zones: Vec<_> = root
        .find("rect")
        .into_iter()
        .filter(|n| n.attr("data-region") == Some("ThermalRunaway"))
        .collect();
    assert_eq!(zones.len(), 2);
    for zone in zones {
        assert!(value(zone, "width") > 0.0);
        assert!((value(zone, "x") + value(zone, "width") - 972.0).abs() < 0.01);
        assert!(
            root.find("line")
                .iter()
                .any(|line| line.attr("data-series") == Some("r-crit")
                    && line.attr("x1") == zone.attr("x")
                    && line.attr("x2") == zone.attr("x"))
        );
    }
}

fn strict(output: &SignoffOutput) {
    let script = r#"
import json, math, sys
from xml.etree import ElementTree as ET

def reject(token):
    raise ValueError(token)

def unique(pairs):
    assert len(pairs) == len(dict(pairs))
    return dict(pairs)

def same(a, b):
    assert math.isfinite(float(a)) and float(a).hex() == float(b).hex(), (a, b)

html, raw, sobol, thermal = sys.stdin.buffer.read().decode().split('\0')
page = ET.fromstring(html)
assert page.find('.//template').text == raw
data = json.loads(raw, parse_constant=reject, object_pairs_hook=unique)
json.dumps(data, allow_nan=False)
assert data['schema'] == 'recant.viz.signoff.v1'
assert data['provenance'] == '[I] UNCALIBRATED'
assert data['note'] == page.find('.//p').text
a, b = ET.fromstring(sobol), ET.fromstring(thermal)
assert len(page.findall('.//{*}svg')) == 2
assert a.tag == b.tag == '{http://www.w3.org/2000/svg}svg'
assert b.find('{*}desc').text == data['thermal']['label']
for root in (a, b):
    for el in root.findall('.//*[@data-series]'):
        assert {'data-index','data-source'} <= el.attrib.keys()
rows = data['workloads']
for j, rate in enumerate(data['mean_win_rates']):
    bar = a.find(f".//*[@data-series='win-rate-{j}'][@data-index='{len(rows)}']")
    same(bar.get('data-source'), rate)
for idx, row in enumerate(rows):
    group = a.findall('.//{*}g[@data-workload]')[idx]
    assert group.get('data-workload') == row['name']
    for el in group.findall('.//*[@data-factor]'):
        key, number = el.get('data-series').rsplit('-', 1)
        assert int(number) == idx
        factor = row['factors'][int(el.get('data-index'))]
        assert el.get('data-factor') == factor['factor']
        same(el.get('data-source'), factor[key.replace('-', '_')])
    for j, rate in enumerate(row['win_rates']):
        bar = a.find(f".//*[@data-series='win-rate-{j}'][@data-index='{idx}']")
        assert bar.get('data-architecture') == data['architectures'][j]
        same(bar.get('data-source'), rate)
t = data['thermal']
for name, field in [('r-crit','r_crit_k_per_w'), ('r-nominal','nominal_r_th_k_per_w'), ('t-max','t_max_k')]:
    same(b.find(f".//*[@data-series='{name}']").get('data-source'), t[field])
for i, curve in enumerate(t['curves']):
    for key, field in [('junction-k','junction_k'), ('gain','loop_gain')]:
        series = key + '-' + str(curve['tiers'])
        dots = b.findall(f".//*[@data-series='{series}']")
        for dot, p in zip(dots, curve['points'], strict=True):
            same(dot.get('data-r-th-k-per-w'), p['r_th_k_per_w'])
            same(dot.get('data-source'), p[field])
            assert dot.get('data-state') == p['state']
    point, = [p for p in curve['points'] if p['r_th_k_per_w'] == t['nominal_r_th_k_per_w']]
    same(curve['stability_margin'], 1.0 - point['loop_gain'])
    same(b.find(f".//*[@data-series='stability-margin'][@data-index='{i}']").get('data-source'), curve['stability_margin'])
"#;
    let mut child = Command::new("python3")
        .args(["-I", "-B", "-c", script])
        .stdin(Stdio::piped())
        .spawn()
        .expect("start independent XML and JSON parsers");
    write!(
        child.stdin.take().unwrap(),
        "{}\0{}\0{}\0{}",
        output.html,
        output.json,
        output.sobol_svg,
        output.thermal_svg
    )
    .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn canonical_page_embeds_the_two_standalone_charts() {
    let mut d = SignoffDashboard::demo();
    let out = d.render().unwrap();
    assert_eq!(out, d.render().unwrap());
    assert_eq!(
        out.sobol_svg,
        render_sobol_tornado_svg(&d.workloads).unwrap()
    );
    assert_eq!(
        out.thermal_svg,
        render_thermal_bifurcation_svg(&d.thermal).unwrap()
    );
    assert!(out.html.starts_with("<!DOCTYPE html>"));
    assert!(out.html.contains(&out.sobol_svg) && out.html.contains(&out.thermal_svg));
    assert!(out.html.contains("<strong>[I] UNCALIBRATED</strong>"));
    assert!(out.html.contains("[A] TT"));
    let page = out.html.replace("xmlns=\"http://www.w3.org/2000/svg\"", "");
    for forbidden in [
        "http:",
        "https:",
        "<script",
        "href=",
        "src=",
        "url(",
        "@font-face",
    ] {
        assert!(!page.contains(forbidden));
    }
    strict(&out);
    d.workloads.reverse();
    d.thermal.curves.reverse();
    for w in &mut d.workloads {
        w.factors.reverse();
    }
    assert_eq!(out, d.render().unwrap());
}

#[test]
fn hostile_text_round_trips_and_cannot_create_markup() {
    let mut d = SignoffDashboard::demo();
    let raw = r#"</template><script>&"'\ Ω"#;
    d.workloads[0].name = raw.into();
    d.thermal.label = raw.into();
    d.note = raw.into();
    let out = d.render().unwrap();
    assert!(
        out.sobol_svg
            .contains("&lt;/template&gt;&lt;script&gt;&amp;&quot;&#39;")
    );
    assert!(
        out.thermal_svg
            .contains("&lt;/template&gt;&lt;script&gt;&amp;&quot;&#39;")
    );
    assert!(!out.html.contains("<script"));
    assert!(!out.json.contains(['<', '>', '&']));
    assert!(out.json.contains(r#"\u003cscript\u003e\u0026\"'\\"#));
    strict(&out);
}

#[test]
fn demo_tracks_the_energy_winners_and_balanced_stack_equations() {
    let d = SignoffDashboard::demo();
    let anchors = [
        ("fft8_q15", 3, 0.3148661206059937, 0.3302157369468169),
        ("fir", 3, 0.4073977340303396, 0.4202776295951497),
        ("arx_feistel", 0, 0.2904760982199607, 0.30642131012989776),
        ("baby_jev_tcn", 3, 0.4095144729785509, 0.4187927964710016),
        ("rev_transformer", 3, 0.4156017230210249, 0.4247397701756018),
    ];
    assert_eq!(d.workloads.len(), anchors.len());
    for (row, (key, winner, first, total)) in d.workloads.iter().zip(anchors) {
        assert_eq!(row.name, key);
        assert_eq!(row.win_rates[winner], 1.0);
        let vdd = row
            .factors
            .iter()
            .find(|f| f.factor.label() == "V_DD")
            .unwrap();
        assert_eq!((vdd.s_i, vdd.s_ti), (first, total));
    }
    let power_w = [
        0.2797496942952785,
        0.56512746173555,
        1.1625762346621324,
        2.5182940669104417,
    ];
    for (curve, clock) in d.thermal.curves.iter().zip(power_w) {
        for p in &curve.points {
            let rise = p.junction_k - 358.15;
            let leakage = f64::from(curve.tiers) * 0.01 * ((p.junction_k - 298.15) / 22.0).exp2();
            let slope = leakage * std::f64::consts::LN_2 / 22.0 + 0.001536;
            assert!((p.loop_gain - p.r_th_k_per_w * slope).abs() < 1e-12);
            if p.state == Stability::Stable {
                let power = clock + leakage + 0.106624 + 0.001536 * rise;
                assert!((rise - p.r_th_k_per_w * power).abs() < 1e-9);
            } else {
                assert_eq!((curve.tiers, p.r_th_k_per_w), (8, 9.665));
                assert!(p.loop_gain >= 1.0);
            }
        }
    }
}
