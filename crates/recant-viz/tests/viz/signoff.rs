#![doc = "Check source values, geometry, provenance and the embedded telemetry independently."]

mod guards;

use recant_viz::signoff_dashboard::{SignoffDashboard, SignoffOutput};
use recant_viz::sobol_tornado_svg::{ARCHITECTURES, render_sobol_tornado_svg};
use recant_viz::thermal_bifurcation_svg::{Stability, render_thermal_bifurcation_svg};

use crate::expect::{Expect, check};
use crate::xml::{El, parse};

pub(crate) mod strict_json;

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

fn series<'a>(root: &'a El, name: &str, idx: Option<usize>) -> Vec<&'a El> {
    let mut all = Vec::new();
    root.walk(None, &mut all);
    let idx_s = idx.map(|i| i.to_string());
    all.into_iter()
        .map(|(e, _)| e)
        .filter(|e| {
            e.attr("data-series") == Some(name)
                && idx_s
                    .as_deref()
                    .is_none_or(|s| e.attr("data-index") == Some(s))
        })
        .collect()
}

fn strict(output: &SignoffOutput) {
    use strict_json::same;
    fn src(el: &El) -> &str {
        el.attr("data-source").unwrap()
    }
    let page = parse(&output.html).unwrap();
    let raw = &page.find("template")[0].text;
    assert_eq!(raw, &output.json);
    let data = strict_json::parse_strict(raw).unwrap();
    assert_eq!(data.get("schema").as_str(), "recant.viz.signoff.v1");
    assert_eq!(data.get("provenance").as_str(), "[I] UNCALIBRATED");
    assert_eq!(data.get("note").as_str(), page.find("p")[0].text);
    let (a, b) = (
        parse(&output.sobol_svg).unwrap(),
        parse(&output.thermal_svg).unwrap(),
    );
    assert_eq!(page.find("svg").len(), 2);
    for root in [&a, &b] {
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("xmlns"), Some("http://www.w3.org/2000/svg"));
        let mut all = Vec::new();
        root.walk(None, &mut all);
        for (el, _) in all {
            if el.attr("data-series").is_some() {
                assert!(el.attr("data-index").is_some() && el.attr("data-source").is_some());
            }
        }
    }
    assert_eq!(
        b.find("desc")[0].text,
        data.get("thermal").get("label").as_str()
    );
    let (rows, archs) = (
        data.get("workloads").as_arr(),
        data.get("architectures").as_arr(),
    );
    for (j, rate) in data.get("mean_win_rates").as_arr().iter().enumerate() {
        same(
            src(series(&a, &format!("win-rate-{j}"), Some(rows.len()))[0]),
            rate.as_f64(),
        );
    }
    let groups: Vec<_> = a
        .find("g")
        .into_iter()
        .filter(|e| e.attr("data-workload").is_some())
        .collect();
    for (idx, row) in rows.iter().enumerate() {
        assert_eq!(
            groups[idx].attr("data-workload"),
            Some(row.get("name").as_str())
        );
        let factors = row.get("factors").as_arr();
        let mut sub = Vec::new();
        groups[idx].walk(None, &mut sub);
        for (el, _) in sub
            .into_iter()
            .filter(|(e, _)| e.attr("data-factor").is_some())
        {
            let (key, num) = el.attr("data-series").unwrap().rsplit_once('-').unwrap();
            assert_eq!(num.parse::<usize>().unwrap(), idx);
            let f = &factors[el.attr("data-index").unwrap().parse::<usize>().unwrap()];
            assert_eq!(el.attr("data-factor"), Some(f.get("factor").as_str()));
            same(src(el), f.get(&key.replace('-', "_")).as_f64());
        }
        for (j, rate) in row.get("win_rates").as_arr().iter().enumerate() {
            let bar = series(&a, &format!("win-rate-{j}"), Some(idx))[0];
            assert_eq!(bar.attr("data-architecture"), Some(archs[j].as_str()));
            same(src(bar), rate.as_f64());
        }
    }
    let t = data.get("thermal");
    for (name, field) in [
        ("r-crit", "r_crit_k_per_w"),
        ("r-nominal", "nominal_r_th_k_per_w"),
        ("t-max", "t_max_k"),
    ] {
        same(src(series(&b, name, None)[0]), t.get(field).as_f64());
    }
    let nominal = t.get("nominal_r_th_k_per_w").as_f64();
    for (i, curve) in t.get("curves").as_arr().iter().enumerate() {
        let (tiers, points) = (curve.get("tiers").as_u64(), curve.get("points").as_arr());
        for (key, field) in [("junction-k", "junction_k"), ("gain", "loop_gain")] {
            let dots = series(&b, &format!("{key}-{tiers}"), None);
            assert_eq!(dots.len(), points.len());
            for (dot, p) in dots.into_iter().zip(points) {
                same(
                    dot.attr("data-r-th-k-per-w").unwrap(),
                    p.get("r_th_k_per_w").as_f64(),
                );
                same(src(dot), p.get(field).as_f64());
                assert_eq!(dot.attr("data-state"), Some(p.get("state").as_str()));
            }
        }
        let nom: Vec<_> = points
            .iter()
            .filter(|p| p.get("r_th_k_per_w").as_f64() == nominal)
            .collect();
        assert_eq!(nom.len(), 1);
        let margin = curve.get("stability_margin").as_f64();
        assert_eq!(
            margin.to_bits(),
            (1.0 - nom[0].get("loop_gain").as_f64()).to_bits()
        );
        same(src(series(&b, "stability-margin", Some(i))[0]), margin);
    }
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
    let esc = "&lt;/template&gt;&lt;script&gt;&amp;&quot;&#39;";
    assert!(out.sobol_svg.contains(esc) && out.thermal_svg.contains(esc));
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
