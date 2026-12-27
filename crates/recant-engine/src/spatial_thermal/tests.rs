use super::*;
use crate::gals_exec::Dir;
use crate::hetero_bridge::IslandTech;
use crate::spatial_fabric::SpatialLinkKind::{self, *};
use recant_sim::spatial_cosim::{
    ClockArch, SignoffVerdict, Violation, links::Signal, solve, solver::RunawayCause,
    thermal::ThermalNetwork, transient_step,
};
use std::sync::OnceLock;

fn suite() -> &'static Suite {
    static SUITE: OnceLock<Suite> = OnceLock::new();
    SUITE.get_or_init(|| run_suite().unwrap())
}

fn row(name: &str, fabric: SpatialLinkKind, depth: Depth) -> &'static Row {
    suite()
        .rows
        .iter()
        .find(|r| r.workload == name && r.fabric == fabric && r.depth == depth)
        .unwrap()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= b.abs() * 1e-12, "{a} != {b}");
}

#[test]
fn every_depth_moves_complete_bursts_with_original_widths_and_conversions() {
    assert_eq!(suite().rows.len(), 80);
    for (name, planar_bits, bond_bits, electrical, optical) in [
        ("baby_jev_tcn", 4616, 5480, (83, 96), (181, 194)),
        ("rev_transformer", 1376, 1408, (9, 24), (67, 82)),
        ("hetero_4island_mir", 1024, 1024, (8, 8), (24, 24)),
        ("commit_horizon_mir", 256, 256, (0, 0), (8, 8)),
        ("fft8_spatial_dsp", 2048, 2048, (0, 0), (16, 16)),
    ] {
        for fabric in SpatialLinkKind::ALL {
            let full = &row(name, fabric, Depth::Full).activity;
            for (depth, bound) in [
                (Depth::One, 1),
                (Depth::Two, 2),
                (Depth::Four, 4),
                (Depth::Full, 0),
            ] {
                let case = row(name, fabric, depth);
                let a = &case.activity;
                let r = &a.run;
                assert_eq!(
                    case.committed_words,
                    if name == "commit_horizon_mir" { 8 } else { 0 }
                );
                assert_eq!(r.direction, Dir::Forward);
                assert_eq!(r.internal_burn, 0);
                assert_eq!(
                    (r.eo_events, r.oe_events),
                    if fabric == OpticalWdm {
                        optical
                    } else {
                        electrical
                    }
                );
                assert_eq!(
                    a.channels.iter().map(|c| c.bits).sum::<u128>(),
                    if fabric == HybridBond {
                        bond_bits
                    } else {
                        planar_bits
                    }
                );
                assert_eq!(r.links.len(), full.run.links.len());
                for (c, l) in a.channels.iter().zip(&r.links) {
                    assert_eq!(l.kind, fabric);
                    let size = if bound == 0 {
                        l.traffic.words as usize
                    } else {
                        bound
                    };
                    assert_eq!(l.channel.spec.depth(), size);
                    assert!(l.traffic.max_occupancy <= size);
                    assert_eq!(
                        c.bits,
                        u128::from(c.word_bits) * u128::from(l.traffic.words)
                    );
                    near(c.bit_rate_bps, c.bits as f64 * 1e12 / r.elapsed_ps as f64);
                }
                near(
                    a.link_pj(),
                    r.links.iter().map(|l| l.traffic.energy_pj).sum(),
                );
                near(a.link_pj(), full.link_pj());
                near(r.total_pj, r.compute_pj + a.link_pj());
            }
        }
    }
}

#[test]
fn every_island_and_link_reaches_the_physical_solver_in_order() {
    for case in &suite().rows {
        let a = &case.activity;
        let t = topology(a, Floorplan::default()).unwrap();
        assert_eq!(t.islands.len(), a.run.islands.len());
        assert_eq!(t.links.len(), a.run.links.len());
        for ((island, duty), node) in a.run.islands.iter().zip(&a.islands).zip(&t.islands) {
            let ticks = island.ticks;
            let stalls = ticks.send_stalls + ticks.recv_stalls;
            let cycles = ticks.active_ticks + stalls;
            assert_eq!(duty.elapsed_cycles, cycles);
            assert_eq!(duty.active, ticks.active_ticks as f64 / cycles as f64);
            assert_eq!(duty.stalled, stalls as f64 / cycles as f64);
            assert_eq!(node.activity, duty.active);
            assert_eq!(node.name, island.spec.name);
            assert_eq!(
                node.arch,
                match island.spec.tech {
                    IslandTech::Adiabatic2Lal => ClockArch::TwoLal,
                    IslandTech::AdiabaticS2Lal => ClockArch::S2Lal,
                    IslandTech::PhotonicMzi => ClockArch::OpticalMzi,
                }
            );
            near(node.frequency_hz * island.spec.clock.period_ps as f64, 1e12);
            if case.fabric != HybridBond {
                assert_eq!(node.tier, 0);
            }
        }
        for ((link, c), physical) in a.run.links.iter().zip(&a.channels).zip(&t.links) {
            let ch = link.channel;
            assert_eq!(
                (physical.src as usize, physical.dst as usize),
                (ch.from.0, ch.to.0)
            );
            assert_eq!(physical.kind.key(), case.fabric.key());
            assert_eq!(physical.word_bits, u32::from(c.word_bits));
            near(physical.bit_rate(), c.bit_rate_bps);
            if case.fabric == HybridBond {
                assert_eq!((physical.tsvs, physical.cu_bumps), (32, 64));
                assert_eq!(
                    t.islands[ch.from.0].tier.abs_diff(t.islands[ch.to.0].tier),
                    1
                );
                near(physical.bond_conductance_w_per_k(), 0.0704);
            } else {
                assert_eq!(physical.bond_conductance_w_per_k(), 0.0);
            }
        }
    }
}

#[test]
fn budgets_match_raw_simulation_and_uniform_ambient_reference() {
    for row in &suite().rows {
        let a = &row.activity;
        let t = topology(a, Floorplan::default()).unwrap();
        let sim = solve(&t).unwrap();
        let p = sim.point.unwrap();
        let s = &row.signoff;
        let m = s.metrics.unwrap();
        assert_eq!(
            s.verdict == Verdict::Pass,
            sim.verdict == SignoffVerdict::Pass
        );
        assert_eq!(s.ambient_headroom_k > 0.0, s.verdict == Verdict::Pass);
        let initial = vec![25.0; t.islands.len()];
        let cold = transient_step(&t, &initial, 1e-22).unwrap().point.unwrap();
        near(s.decoupled_power_w, cold.power_w());
        near(m.total_power_w, p.rejected_w);
        near(m.link_power_w, p.islands.iter().map(|i| i.links_w).sum());
        near(
            m.heater_power_w,
            p.links
                .iter()
                .map(|l| l.heaters_w[0] + l.heaters_w[1])
                .sum(),
        );
        assert_eq!(m.heater_power_w > 0.0, row.fabric == OpticalWdm);
        assert!(m.coupled_over_decoupled_ratio > 1.0);
        near(m.coupled_over_decoupled_ratio, p.power_w() / cold.power_w());
        near(
            m.edp_j_s,
            p.power_w() * (a.run.elapsed_ps as f64).powi(2) * 1e-24,
        );
        near(
            m.peak_temp_c,
            p.islands
                .iter()
                .map(|i| i.junction_c)
                .fold(f64::NEG_INFINITY, f64::max),
        );
        near(
            m.min_clock_q,
            p.islands.iter().map(|i| i.q).fold(f64::INFINITY, f64::min),
        );
        near(m.clock_q_margin, m.min_clock_q - t.config.min_q);
        let margin = p
            .links
            .iter()
            .map(|l| match l.signal {
                Signal::Optical { margin_db, .. } | Signal::Serial { margin_db, .. } => margin_db,
                Signal::Synchronous { margin_deg, .. } => margin_deg,
            })
            .fold(f64::INFINITY, f64::min);
        near(m.worst_link_margin, margin);
    }
}

#[test]
fn backpressure_reduces_switching_and_rate_but_increases_tcn_edp() {
    let get = |depth| row("baby_jev_tcn", OpticalWdm, depth);
    let full = get(Depth::Full);
    let f = &full.activity;
    assert_eq!(f.run.elapsed_ps, 30100);
    assert_eq!(f.run.total_send_stalls, 0);
    near(f.link_pj(), 262.875);
    for (depth, ps, send, recv) in [
        (Depth::One, 124600, 1569, 6414),
        (Depth::Two, 63100, 639, 3107),
    ] {
        let r = get(depth);
        let a = &r.activity;
        assert_eq!(
            (
                a.run.elapsed_ps,
                a.run.total_send_stalls,
                a.run.total_recv_stalls
            ),
            (ps, send, recv)
        );
        assert!(a.mean_duty() < f.mean_duty());
        near(a.bit_rate_bps(), 4616e12 / ps as f64);
        assert!(a.bit_rate_bps() < f.bit_rate_bps());
        let base = full.signoff.metrics.unwrap();
        let m = r.signoff.metrics.unwrap();
        assert!(m.peak_temp_c < base.peak_temp_c);
        assert!(m.edp_j_s > 3.0 * base.edp_j_s);
    }
}

#[test]
fn vertical_heat_path_and_physical_ambient_boundary() {
    let r = row("commit_horizon_mir", HybridBond, Depth::Full);
    let mut t = topology(&r.activity, Floorplan::default()).unwrap();
    let net = ThermalNetwork::new(&t).unwrap();
    near(-net.matrix()[0][1], 0.05 + 0.0704);
    assert_eq!(net.sink_w_per_k()[1], 0.0);
    let limit = t.config.ambient_c + r.signoff.ambient_headroom_k;
    assert!(limit > 80.0 && limit < 105.0);
    t.config.ambient_c = limit - 1e-7;
    assert_eq!(solve(&t).unwrap().verdict, SignoffVerdict::Pass);
    t.config.ambient_c = limit + 1e-7;
    assert!(matches!(
        solve(&t).unwrap().verdict,
        SignoffVerdict::Fail(_)
    ));
}

#[test]
fn preserve_stable_failures_and_reject_thermal_runaway() {
    let s = suite();
    let a = &s.rows[s.probe_index].activity;
    let mut floor = Floorplan::default();
    assert_eq!(signoff(a, floor).unwrap().verdict, Verdict::Pass);
    floor.config.min_q = 500.0;
    let clock = signoff(a, floor).unwrap();
    assert_eq!(clock.verdict, Verdict::ClockQFail);
    assert!(clock.metrics.unwrap().clock_q_margin < 0.0);
    floor.config.ambient_c = 106.0;
    let hot = signoff(a, floor).unwrap();
    assert_eq!(hot.verdict, Verdict::ThermalFail);
    assert!(hot.metrics.unwrap().peak_temp_c > 105.0);
    assert!(
        hot.violations
            .iter()
            .any(|v| matches!(v, Violation::ClockQ(_)))
    );
    let wire = &row("rev_transformer", SyncWire, Depth::One).signoff;
    assert_eq!(wire.verdict, Verdict::LinkBudgetFail);
    assert!(wire.metrics.unwrap().worst_link_margin < 0.0);
    assert_eq!(s.probe.verdict, Verdict::Runaway);
    assert_eq!(
        s.probe.violations,
        [Violation::ThermalRunaway(RunawayCause::Cutoff)]
    );
    assert!(s.probe.metrics.is_none());
    assert_eq!(s.probe.ambient_headroom_k, 0.0);
    assert!(s.probe.decoupled_power_w > 40.0);
    assert!(s.stress.config.ambient_c < s.stress.config.t_runaway_c);
}

#[test]
fn invalid_inputs_never_reach_a_verdict() {
    let original = &row("commit_horizon_mir", HybridBond, Depth::One).activity;
    let floor = Floorplan::default();
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -273.15, -300.0] {
        let mut f = floor;
        f.config.ambient_c = value;
        assert!(signoff(original, f).is_err());
    }
    for x in [0.0, -1.0, f64::INFINITY, f64::NAN, 2.0] {
        assert!(
            topology(
                original,
                Floorplan {
                    area_mm2: x,
                    ..floor
                }
            )
            .is_err()
        );
        assert!(
            topology(
                original,
                Floorplan {
                    pitch_um: x,
                    ..floor
                }
            )
            .is_err()
        );
    }
    for i in 0..6 {
        let mut bad = original.clone();
        match i {
            0 => bad.run.elapsed_ps = 0,
            1 => {
                bad.islands.pop();
            }
            2 => bad.channels.push(bad.channels[0]),
            3 => bad.islands[1].tier = 0,
            4 => bad.run.links[0].channel.from.0 = 2,
            _ => bad.run.links[0].eo_events += 1,
        }
        assert!(signoff(&bad, floor).is_err());
    }
    let mut run = original.run.clone();
    assert!(extract(run.clone(), &[0, 1, 0], &[32]).is_err());
    assert!(extract(run.clone(), &[0, 1], &[32, 32]).is_err());
    assert!(extract(run.clone(), &[0, 1], &[0]).is_err());
    run.elapsed_ps = 0;
    assert!(extract(run, &[0, 1], &[32]).is_err());
}

#[test]
fn reports_replay_escape_and_distinguish_runaway_from_zero() {
    let mut independent = run_suite().unwrap();
    let json = report::to_json(suite());
    let md = report::to_markdown(suite());
    assert_eq!(json, report::to_json(&independent));
    assert_eq!(md, report::to_markdown(&independent));
    assert!(json.contains("[I] UNCALIBRATED") && md.contains("[I] UNCALIBRATED"));
    assert_eq!(json.matches("\"vs_full\":").count(), 80);
    assert_eq!(json.matches("\"post_commit_refused\":true").count(), 16);
    assert_eq!(json.matches("\"peak_temp_c\":null").count(), 1);
    assert!(md.contains("| baby_jev_tcn | OpticalWdm | 1 | -0.31486 |"));
    independent.rows[0].workload = "a|\"\\\n\u{1}<a>";
    independent.rows[0]
        .signoff
        .metrics
        .as_mut()
        .unwrap()
        .peak_temp_c = f64::NAN;
    let json = report::to_json(&independent);
    assert!(json.contains(r#"a|\"\\\n\u0001<a>"#));
    assert!(!json.contains("NaN"));
    assert!(report::to_markdown(&independent).contains("a&#124;\"&#92;  &lt;a&gt;"));
}

#[test]
fn corrupted_onnx_witnesses_cannot_produce_activity() {
    let mut cases = crate::spatial_bridge::onnx_suite::run_onnx_suite().unwrap();
    let case = &mut cases[0];
    case.run.committed.values_mut().next().unwrap()[0] ^= 1;
    assert!(workloads::onnx(case, Depth::One).is_err());
    case.run.committed.values_mut().next().unwrap()[0] ^= 1;
    case.run.transfers.values_mut().next().unwrap()[0] ^= 1;
    assert!(workloads::onnx(case, Depth::Full).is_err());
}
