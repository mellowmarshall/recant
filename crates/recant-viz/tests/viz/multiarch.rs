//! Numerical and structural checks against the real simulation outputs.

mod dashboard;
mod fixtures;

use recant_engine::gals_exec::Dir;
use recant_engine::hybrid_partition::{Domain, solve_optimal_partition};
use recant_sim::tank_transient::{ClockFamily, TankSample};
use recant_viz::gals_wdm_svg::{GalsTimeline, render_gals_wdm_svg};
use recant_viz::tank_transient_svg::render_tank_transient_svg;
use recant_viz::yield_hybrid_svg::render_yield_hybrid_svg;

use crate::expect;
use crate::xml::{El, parse};
use fixtures::*;

fn svg(s: &str) -> El {
    dashboard::strict(s, "");
    let root = parse(s).unwrap();
    assert_eq!(root.attr("data-provenance"), Some("[I] UNCALIBRATED"));
    assert!(root.all_text().contains("[I] UNCALIBRATED"));
    assert!(root.find("script").is_empty());
    for bad in [
        "NaN", "Infinity", "=\"inf", ">inf", "-inf", "\0", "\x1b", "\u{ffff}", "\u{fffe}",
    ] {
        assert!(!s.contains(bad), "{bad}");
    }
    expect::data(&root);
    root
}

fn num(node: &El, key: &str) -> u128 {
    node.attr(key).unwrap().parse().unwrap()
}

fn exact(node: &El, key: &str, want: f64) {
    let got = node.attr(key).unwrap().parse::<f64>().unwrap();
    assert_eq!(got.to_bits(), want.to_bits(), "{key} {got} vs {want}");
}

fn tagged<'a>(root: &'a El, tag: &str, key: &str) -> Vec<&'a El> {
    root.find(tag)
        .into_iter()
        .filter(|n| n.attr(key).is_some())
        .collect()
}

#[test]
fn fft_edges_and_link_prices() {
    let demo = fft();
    let modes = modes();
    let trace = GalsTimeline::capture(&demo, &modes, BUDGET).unwrap();
    let report = demo.compare(&modes, BUDGET).unwrap();
    assert_eq!(trace.report(), &report);
    let rendered = render_gals_wdm_svg(&trace);
    let root = svg(&rendered);
    assert!(root.all_text().contains("Exact parity"));
    let rows = tagged(&root, "g", "data-run");
    assert_eq!(rows.len(), modes.len());
    assert!(rendered.contains("send-stall") && rendered.contains("recv-stall"));
    for (node, row) in rows.iter().zip(&report.rows) {
        let run = &row.forward;
        assert_eq!(num(node, "data-elapsed-ps"), run.elapsed_ps);
        let mut engine = demo.executor(&row.mode).unwrap();
        let mut events = [vec![], vec![]];
        let mut prev = engine.stats();
        loop {
            let done = engine.advance(Dir::Forward, 1).unwrap();
            let next = engine.stats();
            for (id, lane) in events.iter_mut().enumerate() {
                let (a, b) = (prev.islands[id], next.islands[id]);
                if a != b {
                    lane.push(if b.active_ticks > a.active_ticks {
                        "active"
                    } else if b.send_stalls > a.send_stalls {
                        "send-stall"
                    } else {
                        "recv-stall"
                    });
                }
            }
            if done {
                break;
            }
            prev = next;
        }
        let lanes = tagged(node, "g", "data-island");
        assert_eq!(lanes.len(), 2);
        for (id, lane) in lanes.iter().enumerate() {
            let c = row.mode.clocks[id];
            let s = run.islands[id];
            assert_eq!(num(lane, "data-period-ps"), c.period_ps.into());
            assert_eq!(num(lane, "data-active-ticks"), s.active_ticks.into());
            assert_eq!(num(lane, "data-send-stalls"), s.send_stalls.into());
            assert_eq!(num(lane, "data-recv-stalls"), s.recv_stalls.into());
            let mut start = u128::from(c.phase_ps);
            let mut drawn = Vec::new();
            for span in tagged(lane, "rect", "data-state") {
                let count = num(span, "data-source");
                assert_eq!(num(span, "data-start-ps"), start);
                start += count * u128::from(c.period_ps);
                assert_eq!(num(span, "data-end-ps"), start);
                drawn.extend(std::iter::repeat_n(
                    span.attr("data-state").unwrap(),
                    count as usize,
                ));
            }
            assert_eq!(drawn, events[id]);
        }
        let links = tagged(node, "g", "data-words");
        assert_eq!(links.len(), 2);
        for (link, stats) in links.iter().zip(&run.links) {
            assert_eq!(num(link, "data-words"), stats.words.into());
            assert_eq!(num(link, "data-max-occupancy"), stats.max_occupancy as u128);
            assert_eq!(num(link, "data-depth"), row.mode.link.depth() as u128);
            assert_eq!(num(link, "data-wavelengths"), row.mode.link.lanes() as u128);
            assert_eq!(
                num(link, "data-peak-busy-lanes"),
                stats.peak_busy_lanes as u128
            );
            assert_eq!(num(link, "data-flight-ps"), stats.flight_ps);
            assert_eq!(num(link, "data-flight-cycles"), stats.flight_cycles);
            exact(
                link,
                "data-peak-lane-utilization",
                stats.peak_lane_utilization,
            );
            exact(link, "data-source", stats.energy_pj);
        }
    }
}

#[test]
fn bounded_trace_and_wide_clocks() {
    let demo = fft();
    assert!(GalsTimeline::capture(&demo, &modes(), 1).is_err());
    let mut mode = modes()[2].clone();
    assert!(GalsTimeline::capture(&demo, &vec![mode.clone(); 129], 1).is_err());
    mode.clocks[0].period_ps = u64::MAX / 64;
    mode.clocks[1].period_ps = u64::MAX;
    let trace = GalsTimeline::capture(&demo, &[mode], BUDGET).unwrap();
    let root = svg(&render_gals_wdm_svg(&trace));
    let time = num(tagged(&root, "g", "data-run")[0], "data-elapsed-ps");
    assert!(time > u64::MAX.into());
    assert_eq!(time, trace.report().rows[0].forward.elapsed_ps);
}

#[test]
fn tank_samples_and_ledger() {
    for family in [ClockFamily::Lal2, ClockFamily::S2lal] {
        let (report, samples) = burst(family, 2);
        let root = svg(&render_tank_transient_svg(&report, &samples).unwrap());
        let m = report.overall;
        let ledger = tagged(&root, "g", "data-loaded-q")[0];
        exact(ledger, "data-loaded-q", m.loaded_q);
        exact(ledger, "data-effective-eta", m.effective_eta);
        exact(ledger, "data-peak-voltage-droop-v", m.peak_voltage_droop_v);
        exact(
            ledger,
            "data-energy-balance-rel-err",
            m.energy_balance_rel_err,
        );
        exact(ledger, "data-max-phase-skew-s", m.max_phase_skew_s);
        exact(ledger, "data-jitter-rms-s", report.config.jitter_rms_s);
        let charge = ledger
            .attr("data-charge-residual-c")
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!(charge > 0.0 && charge < report.config.c_base_f * report.config.vdd_v * 0.001);
        assert_eq!(root.find("polyline").len(), 2 * family.phases());
        let mut expected = expect::Expect::new();
        for k in 0..family.phases() {
            let mut phase = samples.iter().filter(|s| s.phase == k).enumerate();
            for (i, s) in &mut phase {
                expected.insert((format!("voltage-v-{k}"), i), s.voltage_v);
                expected.insert((format!("current-a-{k}"), i), s.current_a);
                if i % report.steps_per_cycle == 0 {
                    expected.insert((format!("jitter-s-{k}"), i), s.jitter_s);
                }
            }
        }
        expect::check(&root, &expected);
        for group in tagged(&root, "g", "data-phase") {
            let phase = num(group, "data-phase") as usize;
            let bank: Vec<_> = samples.iter().filter(|s| s.phase == phase).collect();
            for circle in group.find("circle") {
                let sample = bank[num(circle, "data-index") as usize];
                exact(circle, "data-time-s", sample.time_s);
                assert_eq!(num(circle, "data-cycle"), sample.cycle as u128);
            }
        }
    }
}

#[test]
fn tank_flat_tiny_and_overflowing_spans() {
    let (mut report, mut samples) = burst(ClockFamily::Lal2, 1);
    let tiny = f64::from_bits(1);
    for (a, b) in [
        (0.0, 0.0),
        (tiny, tiny * 2.0),
        (-f64::MAX, f64::MAX),
        (1e308, 1e308_f64.next_up()),
    ] {
        let input = [a, b].map(|v| TankSample {
            voltage_v: v,
            current_a: v,
            jitter_s: 0.0,
            time_s: v.max(0.0),
            ..samples[0]
        });
        let root = svg(&render_tank_transient_svg(&report, &input).unwrap());
        let points = tagged(&root, "circle", "data-source");
        exact(points[0], "data-source", a);
        exact(points[1], "data-source", b);
        assert_eq!(points[0].attr("cy") == points[1].attr("cy"), a == b);
        for label in root.find("text") {
            assert!(label.text.len() < 200);
            if let Ok(number) = label.text.parse::<f64>() {
                assert!(number.is_finite(), "{}", label.text);
            }
        }
    }
    assert!(render_tank_transient_svg(&report, &vec![samples[0]; 65_537]).is_err());
    samples[0].phase = 4;
    assert!(render_tank_transient_svg(&report, &samples).is_err());
    samples[0].phase = 0;
    samples[0].time_s = f64::NAN;
    assert!(render_tank_transient_svg(&report, &samples).is_err());
    report.overall.loaded_q = f64::INFINITY;
    assert!(render_tank_transient_svg(&report, &[]).is_err());
}

#[test]
fn paired_thresholds_for_each_loss_and_phase() {
    let report = partition(false);
    let mut points = sweep();
    assert_ne!(points[0].loss_db, points[4].loss_db);
    let root = svg(&render_yield_hybrid_svg(&points, &report).unwrap());
    assert_eq!(tagged(&root, "polygon", "data-band").len(), 12);
    let markers = tagged(&root, "circle", "data-yield-99");
    assert_eq!(markers.len(), 4 * points.len());
    for marker in markers {
        let p = points[num(marker, "data-index") as usize];
        let m = if marker.attr("data-series").unwrap().ends_with("-trimmed") {
            p.trimmed
        } else {
            p.untrimmed
        };
        exact(marker, "data-sigma-phase-rad", p.config.sigma_phase_rad);
        exact(marker, "data-loss-db", p.loss_db);
        exact(marker, "data-yield-99", m.fidelity.yield_99);
        exact(marker, "data-source", m.fidelity.yield_95);
        exact(marker, "data-yield-90", m.fidelity.yield_90);
        exact(marker, "data-energy-per-op-j", m.energy_per_op_j);
    }
    points[0].trimmed.fidelity.yield_90 = f64::NAN;
    assert!(render_yield_hybrid_svg(&points, &report).is_err());
}

#[test]
fn dp_prices_boundaries_and_feasibility() {
    let mut mixed = partition(false);
    let root = svg(&render_yield_hybrid_svg(&[], &mixed).unwrap());
    let path = &mixed.optimal_hybrid;
    assert_eq!(path.assignment[1], Domain::Adiabatic2Lal);
    let stages = tagged(&root, "rect", "data-domain");
    assert_eq!(stages.len(), path.assignment.len());
    for (i, stage) in stages.iter().enumerate() {
        let domain = path.assignment[i];
        let cost = mixed.prices[i].cost(domain).unwrap();
        assert_eq!(stage.attr("data-domain").unwrap(), format!("{domain:?}"));
        exact(stage, "data-source", cost.energy_j);
        exact(stage, "data-latency-s", cost.latency_s);
    }
    let marks = tagged(&root, "g", "data-eoe");
    assert_eq!(marks.len(), path.eoe_crossings);
    let boundaries: Vec<_> = marks
        .iter()
        .map(|n| (num(n, "data-boundary"), n.attr("data-eoe").unwrap()))
        .collect();
    assert_eq!(boundaries, [(0, "E→O"), (1, "O→E"), (2, "E→O"), (3, "O→E")]);
    mixed.optimal_hybrid.eoe_crossings = 0;
    assert!(render_yield_hybrid_svg(&[], &mixed).is_err());

    let mut spec = partition(true).spec;
    spec.host_entry = false;
    spec.host_exit = false;
    spec.max_latency_s = Some(
        solve_optimal_partition(&spec)
            .unwrap()
            .optimal_hybrid
            .total_latency_s,
    );
    let mut r = solve_optimal_partition(&spec).unwrap();
    let root = svg(&render_yield_hybrid_svg(&[], &r).unwrap());
    assert!(tagged(&root, "g", "data-eoe").is_empty());
    let rows = tagged(&root, "circle", "data-placement");
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].attr("data-feasible"), Some("false"));
    assert_eq!(rows[0].attr("data-pareto"), Some("false"));
    assert_eq!(rows[3].attr("data-pareto"), Some("true"));
    for (marker, p) in rows.iter().zip([
        &r.all_2lal,
        r.all_photonic_si.as_ref().unwrap(),
        r.all_photonic_ln.as_ref().unwrap(),
        &r.optimal_hybrid,
    ]) {
        exact(marker, "data-source", p.total_energy_j);
        exact(marker, "data-latency-s", p.total_latency_s);
        assert_eq!(num(marker, "data-eoe-crossings"), p.eoe_crossings as u128);
    }
    r.optimal_hybrid.total_latency_s = f64::INFINITY;
    assert!(render_yield_hybrid_svg(&[], &r).is_err());
}
