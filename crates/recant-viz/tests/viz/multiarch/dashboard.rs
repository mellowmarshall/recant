//! Cross-check XML and strict JSON with independent standard-library parsers.

use std::collections::BTreeMap;

use recant_sim::tank_transient::ClockFamily;
use recant_viz::gals_wdm_svg::{GalsTimeline, render_gals_wdm_svg};
use recant_viz::multiarch_dashboard::MultiarchDashboard;
use recant_viz::tank_transient_svg::render_tank_transient_svg;
use recant_viz::yield_hybrid_svg::render_yield_hybrid_svg;

use super::fixtures::*;
use crate::signoff::strict_json::{Json, parse_strict, same};
use crate::xml::{El, parse};

fn with_attr<'a>(root: &'a El, key: &str) -> Vec<&'a El> {
    let mut all = Vec::new();
    root.walk(None, &mut all);
    all.into_iter()
        .map(|(e, _)| e)
        .filter(|e| e.attr(key).is_some())
        .collect()
}

pub(super) fn strict(document: &str, summary: &str) {
    let root = parse(document).unwrap();
    if summary.is_empty() {
        assert_eq!(root.name, "svg");
        assert_eq!(root.attr("xmlns"), Some("http://www.w3.org/2000/svg"));
        return;
    }
    assert_eq!(root.find("template")[0].text, summary);
    let data = parse_strict(summary).unwrap();
    assert_eq!(data.get("schema").as_str(), "recant.viz.multiarch.v1");
    assert_eq!(data.get("provenance").as_str(), "[I] UNCALIBRATED");
    let svgs = root.find("svg");
    assert_eq!(svgs.len(), 3);
    let [gals, tank, hybrid] = [svgs[0], svgs[1], svgs[2]];
    let runs = with_attr(gals, "data-run");
    let gals_rows = data.get("gals").get("rows").as_arr();
    assert_eq!(runs.len(), gals_rows.len());
    assert_eq!(data.get("exact_parity").as_bool(), !runs.is_empty());
    for (row, info) in runs.iter().zip(gals_rows) {
        assert_eq!(
            row.attr("data-elapsed-ps")
                .unwrap()
                .parse::<u128>()
                .unwrap(),
            info.get("elapsed_ps").as_u128()
        );
        let links = with_attr(row, "data-words");
        let info_links = info.get("links").as_arr();
        assert_eq!(links.len(), info_links.len());
        for (link, values) in links.into_iter().zip(info_links) {
            same(
                link.attr("data-source").unwrap(),
                values.get("energy_pj").as_f64(),
            );
            assert_eq!(
                link.attr("data-words").unwrap().parse::<u64>().unwrap(),
                values.get("words").as_u64()
            );
            same(
                link.attr("data-peak-lane-utilization").unwrap(),
                values.get("peak_lane_utilization").as_f64(),
            );
        }
    }
    let ledger = with_attr(tank, "data-loaded-q")[0];
    let overall = data.get("tank").get("overall");
    for k in [
        "effective_eta",
        "loaded_q",
        "peak_voltage_droop_v",
        "energy_balance_rel_err",
        "max_phase_skew_s",
    ] {
        same(
            ledger
                .attr(&format!("data-{}", k.replace('_', "-")))
                .unwrap(),
            overall.get(k).as_f64(),
        );
    }
    let charge = data.get("charge_residual_c");
    if charge.is_null() {
        assert_eq!(ledger.attr("data-charge-residual-c"), Some("null"));
    } else {
        same(
            ledger.attr("data-charge-residual-c").unwrap(),
            charge.as_f64(),
        );
    }
    let mut banks: BTreeMap<u64, Vec<&[Json]>> = BTreeMap::new();
    for row in data.get("samples").as_arr() {
        let cols = row.as_arr();
        banks.entry(cols[0].as_u64()).or_default().push(cols);
    }
    for group in with_attr(tank, "data-phase") {
        let phase: u64 = group.attr("data-phase").unwrap().parse().unwrap();
        for point in &group.children {
            let Some(src) = point.attr("data-source") else {
                continue;
            };
            let idx: usize = point.attr("data-index").unwrap().parse().unwrap();
            let sample = banks[&phase][idx];
            same(point.attr("data-time-s").unwrap(), sample[2].as_f64());
            let col = match point
                .attr("data-series")
                .unwrap()
                .split('-')
                .next()
                .unwrap()
            {
                "voltage" => 3,
                "current" => 4,
                "jitter" => 5,
                other => panic!("unexpected series {other}"),
            };
            same(src, sample[col].as_f64());
        }
    }
    let yield_arr = data.get("yield").as_arr();
    for point in with_attr(hybrid, "data-yield-99") {
        let corner = &yield_arr[point.attr("data-index").unwrap().parse::<usize>().unwrap()];
        same(
            point.attr("data-loss-db").unwrap(),
            corner.get("loss_db").as_f64(),
        );
        same(
            point.attr("data-sigma-phase-rad").unwrap(),
            corner.get("sigma_phase_rad").as_f64(),
        );
        let pol_key = point
            .attr("data-series")
            .unwrap()
            .split('-')
            .nth(1)
            .unwrap();
        let policy = corner.get(pol_key);
        same(
            point.attr("data-source").unwrap(),
            policy.get("yield_95").as_f64(),
        );
        same(
            point.attr("data-yield-99").unwrap(),
            policy.get("yield_99").as_f64(),
        );
        same(
            point.attr("data-yield-90").unwrap(),
            policy.get("yield_90").as_f64(),
        );
        same(
            point.attr("data-energy-per-op-j").unwrap(),
            policy.get("energy_per_op_j").as_f64(),
        );
    }
    let best = data.get("hybrid").get("optimal_hybrid");
    let domains: Vec<&str> = with_attr(hybrid, "data-domain")
        .into_iter()
        .map(|e| e.attr("data-domain").unwrap())
        .collect();
    let want_domains: Vec<&str> = best
        .get("assignment")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect();
    assert_eq!(domains, want_domains);
    assert_eq!(
        with_attr(hybrid, "data-eoe").len() as u64,
        best.get("eoe_crossings").as_u64()
    );
    let cost = with_attr(hybrid, "data-placement")
        .into_iter()
        .find(|e| e.attr("data-placement") == Some("DP optimum"))
        .unwrap();
    same(
        cost.attr("data-source").unwrap(),
        best.get("total_energy_j").as_f64(),
    );
    same(
        cost.attr("data-latency-s").unwrap(),
        best.get("total_latency_s").as_f64(),
    );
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
