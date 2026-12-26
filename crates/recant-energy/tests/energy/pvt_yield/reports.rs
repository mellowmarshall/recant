use super::*;

fn plan(samples: usize) -> YieldConfig {
    YieldConfig {
        samples,
        ..YieldConfig::default()
    }
}

#[test]
fn fixed_point_has_zero_variance_and_a_single_tie_winner() {
    let cfg = SystemConfig {
        alpha: 0.0,
        link_bits_per_op: 0.0,
        cmos_cycles_per_op: 100.0,
        ..SystemConfig::default()
    };
    for samples in [1, 31] {
        let config = YieldConfig {
            space: PvtSpace { lo: tt(), hi: tt() },
            ..plan(samples)
        };
        let report = analyze_yield(workload(cfg), config).unwrap();
        for a in report.architectures {
            for o in [a.energy_pj_per_op, a.edp] {
                assert_eq!(o.sensitivity, [Sensitivity::default(); 5]);
                assert_eq!(o.quantiles.min, o.quantiles.max);
                assert_eq!(o.worst_sample, o.worst_vertex);
                assert_eq!(o.worst_vertex.corner, tt());
                let expected = if a.arch == Monolithic2Lal4Phase {
                    1.0
                } else {
                    0.0
                };
                assert_eq!(o.win_rate, expected);
            }
        }
    }
}

#[test]
fn paired_wins_and_margin_yield_match_independent_draws() {
    let cfg = SystemConfig {
        e_cmos_j_per_op: 1.05e-12,
        cmos_cycles_per_op: 50.0,
        alpha: 0.0,
        ..SystemConfig::default()
    };
    let config = YieldConfig {
        target_margin: 0.1,
        ..plan(256)
    };
    let report = analyze_yield(workload(cfg), config).unwrap();
    let model = PvtModel::new(cfg, HZ).unwrap();
    let mut wins = [0; 2];
    let mut hits = [0; 2];
    for [z, v, t, q, l] in Sobol::<5>::new().unwrap().take(config.samples) {
        let p = PvtCorner {
            process_sigma: -3.0 + 6.0 * z,
            vdd_v: 0.63 + 0.14 * v,
            temp_c: 25.0 + 100.0 * t,
            tank_q_scale: 0.75 + 0.5 * q,
            optical_loss_scale: 0.75 + 0.5 * l,
        };
        let a = model.evaluate(Monolithic2Lal4Phase, p).unwrap();
        let b = model.evaluate(ReferenceRv32Cmos, p).unwrap();
        for (i, (x, y)) in [
            (a.energy_per_op_j, b.energy_per_op_j),
            (a.edp_per_op_js, b.edp_per_op_js),
        ]
        .into_iter()
        .enumerate()
        {
            wins[i] += usize::from(x < y);
            hits[i] += usize::from(x < 0.9 * y);
        }
    }
    let mono = &report.architectures[0];
    for (i, o) in [&mono.energy_pj_per_op, &mono.edp].into_iter().enumerate() {
        assert!(hits[i] > 0 && hits[i] < wins[i] && wins[i] < config.samples);
        assert_eq!(o.win_rate, wins[i] as f64 / 256.0);
        assert_eq!(o.yield_rate, hits[i] as f64 / 256.0);
    }
    assert_ne!(wins[0], wins[1]);
}

#[test]
fn workloads_use_matching_cmos_units_and_schedules() {
    let suite = canonical_workloads().unwrap();
    let expected = [
        ("fft8_q15", 12, 1147, 728.928, 290430., 192.),
        ("fir", 4, 54, 404.147, 169052., 904.),
        ("arx_feistel", 4, 428, 105.185, 37297., 160.),
        ("baby_jev_tcn", 604, 6041, 182.821, 75145., 256.),
        ("rev_transformer", 208, 1040, 182.821, 75145., 256.),
    ];
    assert_eq!(suite.len(), expected.len());
    for (w, (name, ops, cycles, nj, ticks, units)) in suite.iter().zip(expected) {
        let c = w.system;
        assert_eq!(w.name, name);
        assert_eq!((c.batch_ops, c.batch_cycles), (ops, cycles));
        assert_eq!(c.e_cmos_j_per_op, nj * 1e-9 / units);
        assert_eq!(c.cmos_cycles_per_op, ticks / units);
        assert_eq!(c.f_cmos_hz, 500e6);
    }
}

#[test]
fn replay_both_maxima_and_conserve_wins_for_every_workload() {
    let reports = pvt_yield_suite(plan(128)).unwrap();
    assert_eq!(reports, pvt_yield_suite(plan(128)).unwrap());
    for report in reports {
        let model = PvtModel::new(report.workload.system, HZ).unwrap();
        assert_eq!(report.architectures.len(), 5);
        let mut wins = [0.0; 2];
        for (a, arch) in report.architectures.iter().zip(SystemArchKind::ALL) {
            assert_eq!(a.arch, arch);
            let costs = |p| {
                let pt = model.evaluate(arch, p).unwrap();
                [pt.energy_per_op_j * 1e12, pt.edp_per_op_js]
            };
            for (i, o) in [&a.energy_pj_per_op, &a.edp].into_iter().enumerate() {
                wins[i] += o.win_rate;
                assert!((0.0..=1.0).contains(&o.yield_rate));
                if arch == ReferenceRv32Cmos {
                    assert_eq!(o.yield_rate, 0.0);
                }
                let q = o.quantiles;
                assert!(q.min <= q.p05 && q.p05 <= q.p50 && q.p50 <= q.p95 && q.p95 <= q.max);
                assert_eq!(o.worst_sample.value, q.max);
                assert_eq!(costs(o.worst_sample.corner)[i], q.max);
                assert_eq!(costs(o.worst_vertex.corner)[i], o.worst_vertex.value);
                let mut maximum = 0.0_f64;
                for mask in 0..32 {
                    let p = PvtCorner {
                        process_sigma: if mask & 1 == 0 { -3.0 } else { 3.0 },
                        vdd_v: if mask & 2 == 0 { 0.63 } else { 0.77 },
                        temp_c: if mask & 4 == 0 { 25.0 } else { 125.0 },
                        tank_q_scale: if mask & 8 == 0 { 0.75 } else { 1.25 },
                        optical_loss_scale: if mask & 16 == 0 { 0.75 } else { 1.25 },
                    };
                    maximum = maximum.max(costs(p)[i]);
                }
                assert_eq!(o.worst_vertex.value, maximum);
                if arch != Hybrid2LalPhotonicWdm {
                    assert_eq!(o.sensitivity[4], Sensitivity::default());
                }
            }
        }
        assert_eq!(wins, [1.0; 2]);
    }
}

#[test]
fn renderers_escape_labels_disclose_projections_and_normalize_zero() {
    let mut r = analyze_yield(workload(SystemConfig::default()), plan(8)).unwrap();
    r.workload.name = "x|`<>&\n\t\\\"\u{0}\u{2028}".into();
    r.config.target_margin = -0.0;
    r.architectures[0].energy_pj_per_op.sensitivity[1].s_i = -0.0;
    r.architectures[1].edp.quantiles.min = f64::INFINITY;
    r.architectures[1].edp.quantiles.max = f64::NAN;
    let reports = [r];
    let json = render_json(&reports);
    let md = render_markdown(&reports);
    assert_eq!(json, render_json(&reports));
    assert_eq!(md, render_markdown(&reports));
    for out in [&json, &md] {
        assert!(out.contains("[I] UNCALIBRATED") && out.contains("[A] TT 0.70 V"));
        assert!(!out.contains("-0.0") && !out.contains("-0e"));
        assert!(!out.contains("NaN") && !out.contains("inf"));
        assert!(out.contains("null"));
    }
    assert!(json.contains(r#""name":"x|`<>&\u000a\u0009\\\"\u0000\u2028""#));
    assert!(md.contains(r#"x&#124;&#96;&#60;&#62;&#38;\u000a\u0009&#92;"\u0000\u2028"#));
    assert!(md.starts_with("# PVT yield — [I] UNCALIBRATED"));
}
