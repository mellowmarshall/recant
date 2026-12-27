#![doc = "Edition 2028 roofline transitions, calibrated inputs, and sweep invariants."]

use recant_baseline::core::Core;
use recant_baseline::spatial_crossover as crossover;
use recant_baseline::spatial_roofline::*;
use recant_baseline::system_envelope::SystemConfig;

fn near(actual: f64, expected: f64) {
    assert!(
        (actual / expected - 1.0).abs() < 2e-12,
        "{actual:e} vs {expected:e}"
    );
}

fn fft() -> Workload {
    workloads()
        .unwrap()
        .into_iter()
        .find(|w| w.name == "fft_butterfly")
        .unwrap()
}

fn point(w: &Workload, fabric: Fabric, hz: f64, cfg: Config) -> Point {
    evaluate_point(w, fabric, hz, cfg).unwrap()
}

#[test]
fn counts_use_checked_pipeline_traffic_and_causal_macs() {
    let batch = workloads().unwrap();
    let expected = [
        ("linear_stream", 10., 20., 3),
        ("fft_butterfly", 120., 24., 4),
        ("tcn_baby_jev", 1208., 48., 7),
        ("aead_pipeline", 1160., 496., 5),
        ("qconv_tile", 512., 16., 4),
        ("auv_ekf", 288., 36., 2),
    ];
    assert_eq!(batch.len(), expected.len());
    for (w, (name, ops, words, islands)) in batch.iter().zip(expected) {
        assert_eq!(
            (
                w.name.as_str(),
                w.reversible_ops,
                w.transferred_words,
                w.islands
            ),
            (name, ops, words, islands)
        );
        near(w.intensity().unwrap(), ops / words);
    }
}

#[test]
fn ridge_replay_and_both_sides_on_every_fabric() {
    let mut w = fft();
    w.ipc = 1.25;
    let cfg = Config {
        tdp_watts: 10.,
        ..Config::default()
    };
    for (f, gbps) in Fabric::ALL.into_iter().zip([32., 320., 100., 800.]) {
        let run = |w: &Workload| point(w, f, 2e8, cfg);
        let p = run(&w);
        near(p.bandwidth_gbps, gbps);
        near(p.ceilings.compute_gops, 1.);
        near(p.ceilings.ridge_oi, 32. / gbps);
        w.transferred_words = 1.;
        w.reversible_ops = p.ceilings.ridge_oi;
        let ridge = run(&w);
        near(ridge.throughput_gops, ridge.ceilings.compute_gops);
        near(ridge.throughput_gops, ridge.ceilings.link_gops);
        w.reversible_ops *= 0.999;
        assert_eq!(run(&w).bottleneck, Bottleneck::LinkBandwidth);
        w.reversible_ops = p.ceilings.ridge_oi * 1.001;
        assert_eq!(run(&w).bottleneck, Bottleneck::Compute);
    }
}

#[test]
fn thermal_root_replays_at_tdp_and_frequency_saturates() {
    let w = fft();
    let cfg = Config::default();
    for f in Fabric::ALL {
        let run = |hz| point(&w, f, hz, cfg);
        let root = run(1e7).ceilings.thermal_compute_hz;
        let knee = run(root);
        near(knee.power_w, cfg.tdp_watts);
        near(knee.ceilings.compute_gops, knee.ceilings.thermal_gops);
        near(knee.sustained_hz, root);
        assert_eq!(run(0.999 * root).bottleneck, Bottleneck::Compute);
        let hot = run(1.001 * root);
        assert_eq!(hot.bottleneck, Bottleneck::ThermalTdp);
        near(hot.sustained_hz, root);
        near(hot.throughput_gops, knee.throughput_gops);
        near(hot.energy_j, knee.energy_j);
    }
}

#[test]
fn only_complete_island_burst_pairs_fit_at_each_boundary() {
    let mut w = fft();
    w.islands = 6;
    for (f, credit) in Fabric::ALL.into_iter().zip([1, 10, 4, 25]) {
        let run = |area_budget_mm2| {
            let cfg = Config {
                area_budget_mm2,
                ..Config::default()
            };
            point(&w, f, 1e7, cfg)
        };
        let full = run(1.);
        assert_eq!(full.fifo_words, w.burst_words + credit);
        let pair = 0.008385 + f64::from(full.fifo_words) * 32. * 1e-7;
        near(full.area_mm2, 6. * pair);
        assert_eq!(run(full.area_mm2).bottleneck, Bottleneck::Compute);
        let mut previous = full.ceilings.fifo_gops;
        for n in (2..=6).rev() {
            let budget = f64::from(n) * pair;
            assert_eq!(run(budget).resident_islands, n);
            let p = run(budget.next_down());
            assert!(p.area_mm2 < budget);
            assert_eq!(p.resident_islands, n - 1);
            assert_eq!(p.bottleneck, Bottleneck::FifoArea);
            assert!(p.ceilings.fifo_gops < previous);
            near(p.throughput_gops, p.ceilings.fifo_gops);
            near(
                p.ceilings.thermal_compute_hz * 6e-9,
                p.ceilings.thermal_gops,
            );
            previous = p.ceilings.fifo_gops;
        }
    }
}

#[test]
fn relaxing_power_or_increasing_intensity_never_decreases_rate() {
    let mut w = fft();
    for f in Fabric::ALL {
        for hz in [1e8, 2e9] {
            let mut last = 0.;
            let mut left_link = false;
            for exponent in -12..=12 {
                w.transferred_words = w.reversible_ops / 2f64.powi(exponent);
                let p = point(&w, f, hz, Config::default());
                assert!(p.throughput_gops >= last);
                last = p.throughput_gops;
                if p.bottleneck == Bottleneck::LinkBandwidth {
                    assert!(!left_link);
                } else {
                    left_link = true;
                }
            }
            assert!(left_link);
            let mut last = 0.;
            for tdp_watts in [1e-6, 1e-5, 0.001, 0.02, 0.05, 0.1, 1.] {
                let cfg = Config {
                    tdp_watts,
                    ..Config::default()
                };
                let p = point(&w, f, hz, cfg);
                assert!(p.throughput_gops >= last);
                assert!(p.power_w <= tdp_watts * (1. + 1e-12));
                last = p.throughput_gops;
            }
        }
    }
}

#[test]
fn exact_gate_rows_and_cmos_instruction_ratios() {
    for w in workloads().unwrap() {
        let s = evaluate_workload(&w, &[1e7], Config::default()).unwrap();
        let prices = match w.kernel {
            "fft" => [(728.928, 36623., 290430.), (102.905, 13064., 14978.)],
            "fir" => [(404.147, 15796., 169052.), (60.346, 6954., 9014.)],
            "qgemm" => [(182.821, 8153., 75145.), (38.073, 4603., 5664.)],
            _ => panic!("unpaired kernel"),
        };
        assert_eq!(s.anchors[0].core, Core::PicoRV32);
        assert_eq!(s.anchors[1].core, Core::Cv32e40p);
        assert!(s.anchors[0].keys.is_none() && s.anchors[1].keys.is_some());
        for (i, (nj, retired, cycles)) in prices.into_iter().enumerate() {
            let a = s.anchors[i];
            near(a.clock_mhz, 500.);
            near(a.pj_per_instruction, nj * 1e3 / retired);
            near(a.cpi, cycles / retired);
            for p in &s.points {
                near(p.cmos[i].energy_ratio * p.energy_j, nj * 1e-9 / retired);
                near(
                    p.cmos[i].edp_ratio * p.edp_js,
                    nj * 1e-9 / retired * a.cpi / 5e8,
                );
            }
        }
    }
}

#[test]
fn shared_route_prices_dual_rails_and_conservation() {
    let w = fft();
    let trace = &crossover::workloads().unwrap()[0];
    let sys = SystemConfig::default();
    for f in Fabric::ALL {
        let price = |medium| {
            let c = crossover::evaluate(trace, medium, crossover::Config::default()).unwrap();
            c.cmos.link_pj / trace.payload_bits()
        };
        let pj = match f {
            Fabric::Wire => price(crossover::Fabric::Wire),
            Fabric::HybridBond => price(crossover::Fabric::HybridBond),
            Fabric::SerDes => sys.serdes_pj_per_bit,
            Fabric::Wdm => price(crossover::Fabric::Wdm),
        };
        let p = point(&w, f, 1e7, Config::default());
        near(p.link_pj, 64. * pj / w.intensity().unwrap());
        let rate = p.throughput_gops * 1e9;
        near(
            p.energy_j,
            (p.compute_pj + p.link_pj) * 1e-12 + p.leakage_w / rate,
        );
        near(p.edp_js, p.energy_j / rate);
        near(p.power_w, rate * p.energy_j);
        let lower_q = point(
            &w,
            f,
            1e7,
            Config {
                tank_q: 60.,
                ..Config::default()
            },
        );
        assert!(lower_q.compute_pj > p.compute_pj);
        assert_eq!(lower_q.link_pj, p.link_pj);
    }
}

#[test]
fn both_energy_knees_and_edp_knee_replay_off_grid() {
    let w = fft();
    let cfg = Config {
        tdp_watts: 10.,
        ..Config::default()
    };
    for f in Fabric::ALL {
        let run = |hz| point(&w, f, hz, cfg);
        let p = run(1e7);
        for (i, c) in p.cmos.into_iter().enumerate() {
            let lo = c.energy_low_hz.unwrap();
            let hi = c.energy_high_hz.unwrap();
            assert!(lo < hi);
            near(run(lo).cmos[i].energy_ratio, 1.);
            near(run(hi).cmos[i].energy_ratio, 1.);
            near(run(c.edp_knee_hz.unwrap()).cmos[i].edp_ratio, 1.);
        }
    }
    let p = point(
        &workloads().unwrap()[0],
        Fabric::SerDes,
        1e7,
        Config::default(),
    );
    assert!(p.cmos[1].energy_low_hz.is_none());
    assert!(p.cmos[1].energy_high_hz.is_none());
    assert!(p.cmos[1].edp_knee_hz.is_none());
}

#[test]
fn analytic_elasticities_match_independent_log_perturbations() {
    let cfg = Config::default();
    let eps: f64 = 1e-5;
    for (w, hz, regime) in [
        (fft(), 1e7, Bottleneck::Compute),
        (
            workloads().unwrap()[0].clone(),
            5e8,
            Bottleneck::LinkBandwidth,
        ),
        (workloads().unwrap()[2].clone(), 1e7, Bottleneck::FifoArea),
        (fft(), 1e9, Bottleneck::ThermalTdp),
    ] {
        let run = |x: f64, y: f64| {
            let mut v = w.clone();
            v.transferred_words /= x.exp();
            let cfg = Config {
                tdp_watts: cfg.tdp_watts * y.exp(),
                ..cfg
            };
            point(&v, Fabric::Wire, hz, cfg)
        };
        let p = run(0., 0.);
        assert_eq!(p.bottleneck, regime);
        let edp = (run(eps, 0.).edp_js / run(-eps, 0.).edp_js).ln() / (2. * eps);
        let rate = (run(0., eps).throughput_gops / run(0., -eps).throughput_gops).ln() / (2. * eps);
        assert!((p.sensitivity.edp_oi - edp).abs() < 1e-8);
        assert!((p.sensitivity.throughput_tdp - rate).abs() < 1e-8);
    }
}

#[test]
fn every_frontier_is_nondominated_and_covers_the_full_sweep() {
    let report = run_suite(&workloads().unwrap(), &FREQUENCIES_HZ, Config::default()).unwrap();
    for s in report.sweeps().values() {
        for (frontier, area) in [(&s.pareto_2d, false), (&s.pareto_3d, true)] {
            let weak = |p: &Point, q: &Point| {
                p.throughput_gops >= q.throughput_gops
                    && p.edp_js <= q.edp_js
                    && (!area || p.area_mm2 <= q.area_mm2)
            };
            for &i in frontier {
                let p = &s.points[i];
                assert!(!s.points.iter().any(|q| weak(q, p) && !weak(p, q)));
            }
            for q in &s.points {
                assert!(frontier.iter().any(|&i| weak(&s.points[i], q)));
            }
        }
    }
    let s = &report.sweeps()["linear_stream"];
    assert!(s.pareto_3d.len() > s.pareto_2d.len());
}

#[test]
fn plateau_ties_prefer_the_lower_requested_frequency() {
    let w = fft();
    let slow = point(&w, Fabric::HybridBond, 1e9, Config::default());
    let fast = point(&w, Fabric::HybridBond, 2e9, Config::default());
    assert_eq!(slow.edp_js, fast.edp_js);
    for obj in [Objectives::ThroughputEdp, Objectives::ThroughputEdpArea] {
        assert_eq!(extract_pareto(&[fast, slow], obj).unwrap(), [1]);
        assert_eq!(extract_pareto(&[slow, fast], obj).unwrap(), [0]);
    }
}

#[test]
fn nonphysical_inputs_overflows_and_unreachable_budgets_fail_closed() {
    let w = fft();
    let cfg = Config::default();
    let run = |v: &Workload, c| evaluate_point(v, Fabric::Wdm, 1e7, c);
    for x in [0., -1., f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(evaluate_point(&w, Fabric::Wire, x, cfg).is_err());
        for set in [
            |v: &mut Workload, n| v.reversible_ops = n,
            |v: &mut Workload, n| v.transferred_words = n,
            |v: &mut Workload, n| v.ipc = n,
        ] {
            let mut v = w.clone();
            set(&mut v, x);
            assert!(run(&v, cfg).is_err());
        }
        for set in [
            |c: &mut Config, n| c.area_budget_mm2 = n,
            |c: &mut Config, n| c.tdp_watts = n,
            |c: &mut Config, n| c.distance_mm = n,
            |c: &mut Config, n| c.tank_q = n,
        ] {
            let mut c = cfg;
            set(&mut c, x);
            assert!(run(&w, c).is_err());
        }
    }
    let tiny = Config {
        area_budget_mm2: 1e-6,
        ..cfg
    };
    assert_eq!(run(&w, tiny), Err(RooflineError::AreaExhausted));
    let tdp_watts = run(&w, cfg).unwrap().leakage_w;
    assert_eq!(
        run(&w, Config { tdp_watts, ..cfg }),
        Err(RooflineError::PowerExhausted)
    );
    let long = Config {
        distance_mm: f64::MAX,
        ..cfg
    };
    assert!(run(&w, long).is_err());
    assert!(evaluate_point(&w, Fabric::Wire, f64::MAX, cfg).is_err());
    for set in [
        |v: &mut Workload| v.burst_words = u32::MAX,
        |v: &mut Workload| v.islands = 1,
        |v: &mut Workload| v.burst_words = 0,
        |v: &mut Workload| v.kernel = "bogus",
        |v: &mut Workload| v.name.clear(),
    ] {
        let mut v = w.clone();
        set(&mut v);
        assert!(run(&v, cfg).is_err());
    }
}

#[test]
fn empty_duplicate_and_excessive_sweeps_are_rejected() {
    let w = fft();
    let cfg = Config::default();
    let obj = Objectives::ThroughputEdpArea;
    assert!(extract_pareto(&[], obj).is_err());
    let mut p = point(&w, Fabric::Wire, 1e7, cfg);
    assert!(matches!(
        extract_pareto(&vec![p; MAX_POINTS + 1], obj),
        Err(RooflineError::Limit("points"))
    ));
    p.edp_js = f64::NAN;
    assert!(extract_pareto(&[p], obj).is_err());
    assert!(run_suite(&[], &[1.], cfg).is_err());
    assert!(evaluate_workload(&w, &[], cfg).is_err());
    assert!(evaluate_workload(&w, &[1.; MAX_FREQS + 1], cfg).is_err());
    assert!(run_suite(&vec![w.clone(); MAX_WORKLOADS + 1], &[1.], cfg).is_err());
    assert!(matches!(
        run_suite(&vec![w.clone(); MAX_WORKLOADS], &[1.; MAX_FREQS], cfg),
        Err(RooflineError::Limit("points"))
    ));
    assert!(run_suite(&[w.clone(), w], &[1e7], cfg).is_err());
}

#[test]
fn canonical_reports_are_byte_stable_and_separate_sources_from_estimates() {
    let mut profiles = workloads().unwrap();
    let mut clocks = FREQUENCIES_HZ.to_vec();
    let a = run_suite(&profiles, &clocks, Config::default()).unwrap();
    profiles.reverse();
    clocks.reverse();
    clocks.push(1e7);
    let b = run_suite(&profiles, &clocks, Config::default()).unwrap();
    let (json, md) = (a.to_json(), a.to_markdown());
    assert_eq!(json, b.to_json());
    assert_eq!(md, b.to_markdown());
    assert!(json.starts_with(r#"{"schema":"recant.baseline.spatial_roofline.v1""#));
    assert!(json.ends_with("}\n") && md.ends_with('\n'));
    assert_eq!(
        json.matches(r#""calibrated":true,"provenance_tag":"[S]""#)
            .count(),
        12
    );
    let tag = r#""calibrated":false,"provenance_tag":"[I]","provenance":"[I] UNCALIBRATED""#;
    assert_eq!(json.matches(tag).count(), 192);
    for key in ["wire", "hybrid_bond", "serdes", "wdm"] {
        assert_eq!(json.matches(&format!(r#""fabric":"{key}""#)).count(), 48);
    }
    for (name, s) in a.sweeps() {
        assert!(md.contains(&format!("## {name} [I] UNCALIBRATED")));
        assert!(json.contains(&format!(r#""pareto_3d":{:?}"#, s.pareto_3d).replace(' ', "")));
    }
    assert!(md.contains("CMOS inputs [S] calibrated"));
    assert!(md.contains("| yes | yes |"));
}

#[test]
fn report_labels_cannot_create_another_cell_or_json_field() {
    let mut w = fft();
    w.name = "a|[x](<b>)\"\\\n\u{2028}*~".into();
    let r = run_suite(&[w], &[1e7], Config::default()).unwrap();
    assert!(
        r.to_json()
            .contains(r#""workload":"a|[x](<b>)\"\\\u000a\u2028*~""#)
    );
    assert!(
        r.to_markdown()
            .contains(r#"a&#124;&#91;x&#93;(&#60;b&#62;)"&#92;\u000a\u2028&#42;&#126;"#)
    );
}

#[test]
fn ramp_clock_and_leakage_match_the_checked_fft_ledger() {
    use recant_spice::tank_schema::{ADDER_SE, PHASES};
    let t = &crossover::workloads().unwrap()[0];
    let sys = SystemConfig::default();
    let ledger = crossover::evaluate(t, crossover::Fabric::Wire, crossover::Config::default())
        .unwrap()
        .adiabatic;
    let stages = t.islands.iter().map(|i| i.stages).sum::<u64>();
    let commits = t.islands.iter().map(|i| i.commits).sum::<usize>();
    let storage = t
        .channels
        .iter()
        .map(|c| c.capacity * c.word_bits)
        .sum::<usize>();
    let taps = PHASES as f64 * sys.rtwo_tap_j_per_cycle;
    let clock = 4. * taps + storage as f64 * sys.hold_j_per_bit_cycle;
    let swing = ledger.compute_pj - commits as f64 * t.anchor.pj_per_instruction + ledger.clock_pj
        - clock * t.makespan_cycles as f64 * 1e12;
    let p = point(&fft(), Fabric::Wire, 1e7, Config::default());
    let bits = f64::from(p.fifo_words) * 32.;
    let overhead = taps + bits * sys.hold_j_per_bit_cycle;
    near(
        p.compute_pj,
        swing * ADDER_SE as f64 / stages as f64 + overhead * 1e12,
    );
    let power = ledger.leakage_pj / ledger.latency_ns * 1e-3;
    near(
        p.leakage_w,
        power + (4. * bits - storage as f64) * sys.parked_w_per_bit,
    );
}
