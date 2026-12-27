use super::*;
use crate::gals_exec::Dir;
use crate::hetero_bridge::IslandTech;
use crate::spatial_fabric::{
    SpatialLinkKind::{self, *},
    SpatialLinkSpec, SpatialRunStats,
};
use recant_sim::spatial_cosim::{ClockArch, solve};
use std::sync::OnceLock;

mod solver;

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
            let period = island.spec.clock.period_ps as f64;
            let elapsed = a.run.elapsed_ps as f64;
            near(duty.active, ticks.active_ticks as f64 * period / elapsed);
            near(duty.stalled, stalls as f64 * period / elapsed);
            assert!((0.0..=1.0).contains(&duty.active));
            assert!((0.0..=1.0).contains(&duty.stalled));
            assert!(duty.active + duty.stalled <= 1.0 + 1e-12);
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
            if case.fabric == SerDes {
                assert_eq!(physical.lanes, 4);
            }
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
fn switching_energy_is_conserved_over_the_forward_makespan() {
    for case in &suite().rows {
        let run = &case.activity.run;
        let t = topology(&case.activity, Floorplan::default()).unwrap();
        let p = solve(&t).unwrap().point.unwrap();
        let elapsed_s = run.elapsed_ps as f64 * 1e-12;
        let joules_per_tick = 20e-12 * t.config.vdd_v.powi(2);
        let ticks: u64 = run.islands.iter().map(|i| i.ticks.active_ticks).sum();
        let active_w: f64 = p.islands.iter().map(|i| i.active_w).sum();
        near(active_w * elapsed_s, ticks as f64 * joules_per_tick);
        for (budget, island) in p.islands.iter().zip(&run.islands) {
            near(
                budget.active_w * elapsed_s,
                island.ticks.active_ticks as f64 * joules_per_tick,
            );
        }
    }
}

#[test]
fn identical_fft_stages_have_equal_duty() {
    for fabric in SpatialLinkKind::ALL {
        for depth in Depth::ALL {
            let a = &row("fft8_spatial_dsp", fabric, depth).activity;
            let d = &a.islands;
            assert_eq!(d[0].active, d[4].active);
            assert_eq!(d[1].active, d[2].active);
            assert_eq!(d[2].active, d[3].active);
        }
    }
}

#[test]
fn backpressure_cannot_reduce_edp_for_the_same_work() {
    for case in suite().rows.iter().filter(|r| r.depth != Depth::Full) {
        let full = row(case.workload, case.fabric, Depth::Full);
        let run = &case.activity.run;
        let base = &full.activity.run;
        assert_eq!(run.islands.len(), base.islands.len());
        for (a, b) in run.islands.iter().zip(&base.islands) {
            assert_eq!(a.ticks.active_ticks, b.ticks.active_ticks);
        }
        assert!(run.elapsed_ps >= base.elapsed_ps);
        let ratio = case.signoff.metrics.unwrap().edp_j_s / full.signoff.metrics.unwrap().edp_j_s;
        assert!(
            ratio >= 1.0,
            "{} {:?} {:?}: {ratio}",
            case.workload,
            case.fabric,
            case.depth
        );
        if run.elapsed_ps == base.elapsed_ps {
            near(ratio, 1.0);
        }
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
fn runaway_does_not_mask_conversion_errors() {
    let s = suite();
    let original = &s.rows[s.probe_index].activity;
    assert_eq!(
        signoff(original, s.stress).unwrap().verdict,
        Verdict::Runaway
    );
    let reject = |corrupt: fn(&mut SpatialRunStats)| {
        let mut a = original.clone();
        corrupt(&mut a.run);
        assert!(signoff(&a, s.stress).is_err());
    };
    reject(|r| r.links[0].eo_events += 1);
    reject(|r| r.links[0].oe_events += 1);
    reject(|r| r.eo_events += 1);
    reject(|r| r.oe_events += 1);
    reject(|r| {
        let link = &mut r.links[0];
        link.eo_events -= 1;
        link.oe_events += 1;
        r.eo_events -= 1;
        r.oe_events += 1;
    });
}

#[test]
fn invalid_energy_ledgers_are_rejected() {
    let original = &row("commit_horizon_mir", HybridBond, Depth::One).activity;
    let reject = |set: fn(&mut SpatialRunStats, f64)| {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            let mut a = original.clone();
            set(&mut a.run, value);
            assert!(topology(&a, Floorplan::default()).is_err());
            assert!(extract(a.run, &[0, 1], &[32]).is_err());
        }
    };
    reject(|r, x| r.compute_pj = x);
    reject(|r, x| r.transport_pj = x);
    reject(|r, x| r.conversion_pj = x);
    reject(|r, x| r.total_pj = x);
    reject(|r, x| r.islands[0].compute_pj = x);
    reject(|r, x| r.links[0].transport_pj = x);
    reject(|r, x| r.links[0].conversion_pj = x);
    reject(|r, x| r.links[0].traffic.energy_pj = x);
}

#[test]
fn reject_invalid_forward_runs_and_traffic_on_both_boundaries() {
    let original = &row("commit_horizon_mir", HybridBond, Depth::One).activity;
    let reject = |corrupt: fn(&mut Activity)| {
        let mut a = original.clone();
        corrupt(&mut a);
        assert!(topology(&a, Floorplan::default()).is_err());
        assert!(signoff(&a, Floorplan::default()).is_err());
        assert!(extract(a.run, &[0, 1], &[a.channels[0].word_bits]).is_err());
    };
    reject(|a| a.run.direction = Dir::Backward);
    reject(|a| a.run.internal_burn = 1);
    reject(|a| a.run.islands[0].spec.clock.period_ps = 0);
    reject(|a| {
        let clock = &mut a.run.islands[0].spec.clock;
        clock.phase_ps = clock.period_ps;
    });
    reject(|a| a.channels[0].word_bits = 0);
    reject(|a| a.channels[0].word_bits = 65);
    reject(|a| a.run.links[0].traffic.words = 0);
    reject(|a| a.run.links[0].traffic.max_occupancy = 0);
    reject(|a| a.run.links[0].traffic.max_occupancy = 2);
    reject(|a| a.run.links[0].channel.spec = SpatialLinkSpec::default_for(HybridBond, 0));
    reject(|a| {
        for island in &mut a.run.islands {
            island.ticks = Default::default();
            island.elapsed_ps = 0;
        }
    });
    let mut empty = original.clone();
    empty.islands.clear();
    assert_eq!(empty.mean_duty(), 0.0);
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
    assert!(
        md.contains(
            "| baby_jev_tcn | OpticalWdm | 1 | -0.11704 | -116.309 | -0.18983 | 14.82866 |"
        )
    );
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
fn markdown_uses_the_actual_probe_and_omits_units_for_missing_margins() {
    let mut s = suite().clone();
    s.rows = vec![
        row("hetero_4island_mir", SyncWire, Depth::One).clone(),
        row("hetero_4island_mir", OpticalWdm, Depth::One).clone(),
    ];
    s.probe_index = 0;
    s.probe = s.rows[0].signoff.clone();
    for row in &mut s.rows {
        row.signoff = signoff(&row.activity, s.stress).unwrap();
    }
    s.stress = Floorplan::default();
    let md = report::to_markdown(&s);
    assert!(md.contains("SerDes uses 4 parallel lanes per link"));
    assert!(md.contains("with FIFO depth 1, 25.0 °C ambient"));
    assert!(md.contains("Peak junction temperature was"));
    assert!(!md.contains("No stable operating point"));
    assert!(!md.contains("— dB") && !md.contains("— deg"));
    assert_eq!(md.matches("| Runaway |").count(), s.rows.len());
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
