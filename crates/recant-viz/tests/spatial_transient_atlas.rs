#![doc = "Replay every atlas path against accepted endpoints and verify both document formats."]

#[path = "viz/signoff/strict_json.rs"]
mod strict_json;
#[path = "viz/xml.rs"]
mod xml;

use recant_energy::spatial_thermal_yield::{
    YieldConfig, space::FACTORS, spatial_thermal_yield_suite,
};
use recant_sim::spatial_cosim::{self, links::Signal};
use recant_sim::spatial_transient::{TransientVerdict, benchmarks, solve_with};
use recant_viz::spatial_transient_atlas::{
    Atlas, Scenario, capture_scenarios, diagnostics_svg, temperature_svg,
};
use std::collections::BTreeSet;
use strict_json::{Json, parse_strict, same};
use xml::{El, parse};

const BADGE: &str = "[I] UNCALIBRATED";

fn config() -> YieldConfig {
    YieldConfig {
        samples: 64,
        ..Default::default()
    }
}

fn number(raw: &str) -> f64 {
    let n: f64 = raw.parse().unwrap();
    assert!(n.is_finite(), "{raw}");
    n
}

fn attr<'a>(el: &'a El, name: &str) -> &'a str {
    el.attr(name)
        .unwrap_or_else(|| panic!("missing {name} on {}", el.name))
}

fn document(source: &str, kind: &str) -> El {
    let root = parse(source).unwrap();
    assert_eq!(root.name, kind);
    assert!(!source.contains("NaN") && !source.contains("Infinity"));
    let mut nodes = Vec::new();
    root.walk(None, &mut nodes);
    for (el, _) in nodes {
        assert!(!matches!(
            el.name.as_str(),
            "script" | "iframe" | "image" | "foreignObject"
        ));
        for (key, v) in &el.attrs {
            assert!(!key.starts_with("on") && !matches!(key.as_str(), "href" | "src"));
            match key.as_str() {
                "x" | "y" | "cx" | "cy" | "r" | "x1" | "x2" | "y1" | "y2" | "width" | "height"
                | "rx" => {
                    number(v);
                }
                "d" => {
                    assert!(v.starts_with('M'));
                    for pair in v[1..].split(['L', 'l']) {
                        let (x, y) = pair.split_once(' ').unwrap();
                        number(x);
                        number(y);
                    }
                }
                _ => {}
            }
        }
    }
    for svg in root.find("svg") {
        assert_eq!(svg.attr("data-provenance"), Some(BADGE));
        assert!(svg.find("text").iter().any(|el| el.text == BADGE));
    }
    root
}

fn optional(v: &Json) -> Option<f64> {
    (!v.is_null()).then(|| v.as_f64())
}

fn path_values(doc: &El, run: &Scenario, metric: &str, name: &str, want: Vec<Option<f64>>) {
    let mut got = vec![None; run.steps.len()];
    let paths = doc.find("path");
    let end = run.steps.last().unwrap().time_s;
    let mut metrics = paths
        .iter()
        .map(|p| attr(p, "data-series"))
        .collect::<Vec<_>>();
    metrics.dedup();
    let row = metrics.iter().position(|&key| key == metric).unwrap();
    let axis = doc
        .find("line")
        .into_iter()
        .filter(|l| l.attr("class") == Some("axis") && l.attr("x1") != l.attr("x2"))
        .nth(row)
        .unwrap();
    let left = number(attr(axis, "x1"));
    let right = number(attr(axis, "x2"));
    let bottom = number(attr(axis, "y1"));
    let label = doc
        .find("text")
        .into_iter()
        .filter(|l| l.attr("transform").is_some())
        .nth(row)
        .unwrap();
    let top = 2.0 * number(attr(label, "y")) - bottom;
    let (lo, hi) = paths
        .iter()
        .filter(|p| p.attr("data-series") == Some(metric))
        .flat_map(|p| attr(p, "data-source").split_whitespace().map(number))
        .chain((metric == "junction_c").then_some(125.0))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    for p in paths
        .into_iter()
        .filter(|p| p.attr("data-series") == Some(metric) && p.attr("data-label") == Some(name))
    {
        let first: usize = attr(p, "data-index").parse().unwrap();
        let mut pairs = attr(p, "d")[1..].trim_end_matches("l0 0").split('L');
        let mut times = attr(p, "data-time-s").split_whitespace();
        for (i, v) in attr(p, "data-source").split_whitespace().enumerate() {
            let index = first + i;
            let step = &run.steps[index];
            same(times.next().unwrap(), step.time_s);
            assert!(got[index].replace(number(v)).is_none());
            let (x, y) = pairs.next().unwrap().split_once(' ').unwrap();
            let expected_y = bottom - (bottom - top) * (number(v) - lo) / (hi - lo);
            assert!(
                (number(y) - expected_y).abs() <= 0.00501,
                "{name} {metric} {index}"
            );
            assert!((number(x) - (left + (right - left) * step.time_s / end)).abs() <= 0.00501);
        }
        assert!(times.next().is_none() && pairs.next().is_none());
    }
    assert_eq!(got, want, "{name} {metric}");
}

#[test]
fn live_paths_match_every_accepted_endpoint_and_parked_interval() {
    let runs = capture_scenarios().unwrap();
    assert_eq!(runs.len(), 4);
    for ((name, topology, cfg), run) in benchmarks::canonical().into_iter().zip(&runs) {
        assert_eq!(name, run.name);
        let mut steps = Vec::new();
        let summary = solve_with(&topology, &cfg, |s| steps.push(s.clone())).unwrap();
        assert_eq!(run.result, summary);
        assert_eq!(run.steps, steps);
        let temp = document(&temperature_svg(run).unwrap(), "svg");
        let diag = document(&diagnostics_svg(run).unwrap(), "svg");
        assert!(temp.all_text().contains("125 °C"));
        assert!(
            temp.find("line")
                .iter()
                .any(|l| l.attr("data-reference-c") == Some("125"))
        );
        assert_eq!(
            temp.find("circle")
                .iter()
                .find_map(|el| el.attr("data-onset-ms"))
                .map(number),
            summary.t_runaway_ms()
        );
        let ripple = summary
            .islands
            .iter()
            .filter_map(|a| a.delta_t_c)
            .reduce(f64::max);
        assert_eq!(
            temp.find("g")
                .iter()
                .find_map(|el| el.attr("data-ripple-k"))
                .map(number),
            ripple
        );
        assert_eq!(temp.all_text().contains("Burst ripple"), ripple.is_some());
        assert_eq!(
            temp.all_text().contains("Runaway onset"),
            summary.t_runaway_ms().is_some()
        );
        for (i, a) in topology.islands.iter().enumerate() {
            assert!(temp.all_text().contains(&a.name));
            let temps: Vec<_> = steps
                .iter()
                .map(|s| Some(s.islands[i].junction_c))
                .collect();
            path_values(&temp, run, "junction_c", &a.name, temps.clone());
            if summary.t_runaway_ms().is_none() {
                path_values(&temp, run, "detail_c", &a.name, temps);
            }
            path_values(
                &diag,
                run,
                "power_w",
                &a.name,
                steps.iter().map(|s| Some(s.islands[i].power_w())).collect(),
            );
            path_values(
                &diag,
                run,
                "clock_q",
                &a.name,
                steps.iter().map(|s| Some(s.islands[i].q)).collect(),
            );
        }
        path_values(
            &diag,
            run,
            "error_j",
            "Step imbalance",
            steps.iter().map(|s| Some(s.energy.error_j())).collect(),
        );
        for (i, l) in topology.links.iter().enumerate() {
            let metric = match summary.links[i].worst.unwrap() {
                Signal::Synchronous { .. } => "margin_deg",
                _ => "margin_db",
            };
            let values = steps
                .iter()
                .map(|s| {
                    s.links[i].signal.map(|sig| match sig {
                        Signal::Synchronous { margin_deg, .. } => margin_deg,
                        Signal::Serial { margin_db, .. } | Signal::Optical { margin_db, .. } => {
                            margin_db
                        }
                    })
                })
                .collect();
            path_values(&diag, run, metric, &l.name, values);
        }
    }
}

#[test]
fn exact_manifest_and_excursion_bars_follow_independent_solves() {
    let out = Atlas::capture(config()).unwrap().render().unwrap();
    let root = parse_strict(&out.json).unwrap();
    assert_eq!(root.get("edition").as_str(), "2028");
    assert_eq!(root.get("provenance").as_str(), BADGE);
    assert!(!root.get("calibrated").as_bool());
    let rows = root.get("scenarios").as_arr();
    assert_eq!(rows.len(), 4);
    let bars = parse(&out.svgs[0].1).unwrap();
    for ((name, t, cfg), row) in benchmarks::canonical().into_iter().zip(rows) {
        let summary = recant_sim::spatial_transient::solve(&t, &cfg).unwrap();
        let steady = spatial_cosim::solve(&t).unwrap().point.map(|p| {
            p.islands
                .iter()
                .map(|a| a.junction_c)
                .reduce(f64::max)
                .unwrap()
        });
        let peak = summary
            .islands
            .iter()
            .map(|a| a.t_max_c)
            .reduce(f64::max)
            .unwrap();
        let ripple = summary
            .islands
            .iter()
            .filter_map(|a| a.delta_t_c)
            .reduce(f64::max);
        assert_eq!(row.get("name").as_str(), name);
        assert_eq!(
            row.get("completed_steps").as_u64(),
            summary.completed_steps as u64
        );
        assert_eq!(row.get("steps").as_u128(), cfg.steps as u128);
        assert_eq!(row.get("t_runaway_c").as_f64(), cfg.t_runaway_c);
        assert_eq!(row.get("peak_c").as_f64(), peak);
        assert_eq!(optional(row.get("ripple_k")), ripple);
        assert_eq!(optional(row.get("t_runaway_ms")), summary.t_runaway_ms());
        assert_eq!(optional(row.get("steady_peak_c")), steady);
        assert_eq!(row.get("error_j").as_f64(), summary.energy.error_j());
        assert_eq!(
            row.get("max_step_error_j").as_f64(),
            summary.max_step_error_j
        );
        let islands = row.get("islands").as_arr();
        assert_eq!(islands.len(), summary.islands.len());
        for (a, expected) in islands.iter().zip(&summary.islands) {
            assert_eq!(a.get("id").as_u64(), u64::from(expected.id));
            assert_eq!(a.get("t_max_c").as_f64(), expected.t_max_c);
            assert_eq!(a.get("t_final_c").as_f64(), expected.t_final_c);
            assert_eq!(optional(a.get("delta_t_c")), expected.delta_t_c);
        }
        for (metric, value) in [("peak_c", Some(peak)), ("steady_peak_c", steady)] {
            let bar = bars.find("rect").into_iter().find(|el| {
                el.attr("data-series") == Some(metric) && el.attr("data-scenario") == Some(name)
            });
            assert_eq!(bar.map(|b| number(attr(b, "data-source"))), value);
        }
    }
}

#[test]
fn reference_yields_and_unclipped_sobol_effects_are_live() {
    let out = Atlas::capture(config()).unwrap().render().unwrap();
    let json = parse_strict(&out.json).unwrap();
    let reports = spatial_thermal_yield_suite(config()).unwrap();
    let rows = json.get("signoff").as_arr();
    assert_eq!(rows.len(), 4);
    let find = |name| parse(&out.svgs.iter().find(|(k, _)| *k == name).unwrap().1).unwrap();
    let signoff = find("signoff.svg");
    let sobol = find("sobol.svg");
    for (i, (row, r)) in rows.iter().zip(reports).enumerate() {
        assert_eq!(row.get("name").as_str(), r.name);
        let rates = r.rates;
        for (key, name, value) in [
            ("yield_pct", "Pass", rates.yield_pct),
            ("runaway_pct", "Runaway", rates.runaway_pct),
            ("thermal_cap_pct", "Junction limit", rates.thermal_cap_pct),
            ("link_margin_pct", "Link or clock", rates.link_margin_pct),
        ] {
            assert_eq!(row.get(key).as_f64(), value);
            let bar = signoff
                .find("g")
                .into_iter()
                .find(|el| {
                    el.attr("data-series") == Some(name) && attr(el, "data-index") == i.to_string()
                })
                .unwrap();
            same(attr(bar, "data-source"), value);
        }
        let factors = row.get("sobol").as_arr();
        assert_eq!(factors.len(), FACTORS.len());
        for (j, cell) in factors.iter().enumerate() {
            assert_eq!(cell.get("factor").as_str(), FACTORS[j]);
            for (response, index) in [
                ("Peak", r.peak_indices[j]),
                ("Headroom", r.headroom_indices[j]),
                ("Pass", r.pass_indices[j]),
            ] {
                let v = cell.get(&response.to_lowercase());
                assert_eq!(v.get("s_i").as_f64(), index.s_i);
                assert_eq!(v.get("s_ti").as_f64(), index.s_ti);
                let el = sobol
                    .find("g")
                    .into_iter()
                    .find(|el| {
                        el.attr("data-series") == Some(response)
                            && el.attr("data-factor") == Some(FACTORS[j])
                            && attr(el, "data-index") == i.to_string()
                    })
                    .unwrap();
                same(attr(el, "data-source"), index.s_ti);
                same(attr(el, "data-first"), index.s_i);
            }
        }
    }
}

#[test]
fn complete_documents_are_self_contained_and_byte_stable() {
    let render = || Atlas::capture(config()).unwrap().render().unwrap();
    let a = render();
    let b = render();
    assert!(a == b);
    let page = document(&a.html, "html");
    assert_eq!(page.find("strong")[0].text, BADGE);
    assert_eq!(page.find("template")[0].text, a.json);
    assert_eq!(page.find("svg").len(), 11);
    assert_eq!(a.svgs.len(), 11);
    let manifest = parse_strict(&a.json).unwrap();
    assert_eq!(manifest.opt("svgs").unwrap().as_arr().len(), 11);
    let mut files = BTreeSet::new();
    for (i, (name, svg)) in a.svgs.iter().enumerate() {
        assert!(files.insert(name));
        assert_eq!(*name, manifest.get("svgs").as_arr()[i].as_str());
        assert!(a.html.contains(svg));
        document(svg, "svg");
    }
}

#[test]
fn adversarial_labels_round_trip_in_text_attributes_and_json() {
    let mut atlas = Atlas::capture(config()).unwrap();
    let payload = r#"</template><script>x</script>&"'\Ω"#;
    let run = &mut atlas.scenarios[0];
    run.name = payload.into();
    run.topology.islands[0].name = payload.into();
    run.topology.links[0].name = payload.into();
    let out = atlas.render().unwrap();
    let page = document(&out.html, "html");
    assert!(!out.json.contains(['<', '>', '&']));
    assert!(
        out.html
            .contains("&lt;/template&gt;&lt;script&gt;x&lt;/script&gt;&amp;&quot;&#39;")
    );
    assert_eq!(page.find("h2")[0].text, payload);
    assert_eq!(page.find("template")[0].text, out.json);
    let json = parse_strict(&out.json).unwrap();
    let run = &json.get("scenarios").as_arr()[0];
    assert_eq!(run.get("name").as_str(), payload);
    assert_eq!(run.get("islands").as_arr()[0].get("name").as_str(), payload);
    for (_, svg) in &out.svgs[1..=2] {
        let root = document(svg, "svg");
        assert!(root.find("title")[0].text.contains(payload));
        assert!(
            root.find("path")
                .iter()
                .any(|p| p.attr("data-label") == Some(payload))
        );
    }
    for s in ["\0", "\t", "\r", "\u{1f}", "\u{85}", "\u{fffe}", "\u{ffff}"] {
        atlas.scenarios[0].name = format!("case{s}");
        assert!(atlas.render().is_err());
        atlas.scenarios[0].name = "valid".into();
        atlas.scenarios[0].topology.islands[0].name = format!("island{s}");
        assert!(atlas.render().is_err());
        atlas.scenarios[0].topology.islands[0].name = "valid".into();
        atlas.scenarios[0].topology.links[0].name = format!("link{s}");
        assert!(atlas.render().is_err());
        atlas.scenarios[0].topology.links[0].name = "valid".into();
    }
}

#[test]
fn malformed_live_trajectories_fail_closed() {
    let mut atlas = Atlas::capture(config()).unwrap();
    let original = atlas.scenarios[0].clone();
    let mut reject = |change: &dyn Fn(&mut Scenario)| {
        atlas.scenarios[0] = original.clone();
        change(&mut atlas.scenarios[0]);
        assert!(temperature_svg(&atlas.scenarios[0]).is_err());
        assert!(diagnostics_svg(&atlas.scenarios[0]).is_err());
        assert!(atlas.render().is_err());
    };
    reject(&|r| r.steps.clear());
    reject(&|r| r.steps[1].islands.clear());
    reject(&|r| r.steps[1].links.clear());
    reject(&|r| r.steps[1].islands.swap(0, 1));
    reject(&|r| r.result.islands.clear());
    reject(&|r| r.steps[0].time_s = -1.0);
    reject(&|r| r.steps[1].time_s = r.steps[0].time_s);
    reject(&|r| r.steps.swap(5, 6));
    reject(&|r| r.topology.islands[0].x_um = f64::NAN);
    reject(&|r| r.topology.islands[0].y_um = f64::INFINITY);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        reject(&|r| r.steps[1].time_s = bad);
        reject(&|r| r.steps[1].islands[0].junction_c = bad);
        reject(&|r| r.steps[1].islands[0].q = bad);
        reject(&|r| r.steps[1].islands[0].clock_w = bad);
        reject(&|r| r.steps[1].energy.energy_in_j = bad);
        reject(&|r| r.result.energy.energy_in_j = bad);
        reject(&|r| r.result.islands[0].delta_t_c = Some(bad));
        reject(&|r| r.steady_peak_c = Some(bad));
        reject(&|r| r.result.verdict = TransientVerdict::ThermalRunaway { onset_ms: bad });
        reject(&|r| {
            let Some(Signal::Synchronous { margin_deg, .. }) = &mut r.steps[10].links[0].signal
            else {
                panic!()
            };
            *margin_deg = bad;
        });
    }
}
