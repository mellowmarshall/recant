use crate::map::{example, lifted};
use recant_engine::map::{
    MapError, MapFailure, MapTelemetry, Mapped, Unsupported, map, map_mem, map_on,
    map_with_telemetry,
};
use recant_mir::wf;

fn check_traffic(m: &Mapped, report: &MapTelemetry) {
    let run = m.plan.execute().unwrap();
    let words = run.engine.counters().forward.link_words;
    assert_eq!(
        report.stages.iter().map(|s| s.wire_length).sum::<u128>(),
        u128::from(words)
    );
    assert_eq!(report.stages, m.telemetry().stages);
}

#[test]
fn bitonic_routes_match_the_executed_sort_and_serialize_identically() {
    let (_, module) = example("scoped/bitonic8");
    let c = wf::check(&module).unwrap();
    let recv: Vec<_> = (0..8).collect();
    let lanes = vec![vec![vec![5, 3, 7, 1, 8, 2, 6, 4]; 3]; 2];
    let plain = map_on(&c, &recv, &lanes, 2).unwrap();
    let run = plain.plan.execute().unwrap();
    assert_eq!(&plain.outputs(&run)[0][0][..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
    let expected = concat!(
        r#"{"sites":2,"stages":[{"executions":3,"wire_length":660,"max_channel_congestion":165,"#,
        r#""ancilla_sites":4,"max_ancillas_per_site":4,"row_span":0,"col_span":3}],"failures":[]}"#
    );
    for _ in 0..3 {
        let (result, report) = map_with_telemetry(&c, 0, &recv, &lanes, Some(2));
        let m = result.unwrap();
        assert_eq!(m.plan.config, plain.plan.config);
        assert_eq!(m.plan.inputs, plain.plan.inputs);
        check_traffic(&m, &report);
        assert_eq!(report.to_json(), expected);
    }
    let local = map(&c, &recv, &lanes[..1]).unwrap();
    let report = local.telemetry();
    check_traffic(&local, &report);
    let s = &report.stages[0];
    assert_eq!((s.wire_length, s.max_channel_congestion), (0, 0));
    assert_eq!((s.row_span, s.col_span), (0, 0));
    assert_eq!((s.ancilla_sites, s.max_ancillas_per_site), (1, 2));
}

#[test]
fn popcount_measures_each_loop_stage_with_outer_and_inner_repeats() {
    let (_, module) = example("scoped/popcount");
    let c = wf::check(&module).unwrap();
    let lanes = vec![vec![vec![0xf0f0f0f0, 0], vec![u32::MAX, 1]]; 2];
    let (result, report) = map_with_telemetry(&c, 0, &[0, 1], &lanes, Some(3));
    let m = result.unwrap();
    check_traffic(&m, &report);
    assert_eq!(report.stages.len(), 3);
    let body = &report.stages[1];
    assert_eq!(body.executions, 2 * 31);
    assert_eq!((body.row_span, body.col_span), (2, 3));
    assert_eq!((body.wire_length, body.max_channel_congestion), (248, 62));
    assert_eq!((body.ancilla_sites, body.max_ancillas_per_site), (4, 2));
    let exit = &report.stages[2];
    assert_eq!((exit.executions, exit.wire_length), (2, 8));
    assert_eq!(report.stages[0].ancilla_sites, 0);
    let run = m.plan.execute().unwrap();
    assert_eq!(
        m.outputs(&run)[0],
        [vec![0xf0f0f0f0, 16], vec![u32::MAX, 33]]
    );
}

#[test]
fn promoted_biquad_keeps_the_refused_single_site_and_the_successful_retry() {
    let (_, module) = example("scoped/iir_biquad_q14");
    let c = wf::check(&module).unwrap();
    let recv: Vec<_> = (0..5).chain(14..22).collect();
    let lanes = [vec![vec![1; recv.len()]]];
    let (result, report) = map_with_telemetry(&c, 12, &recv, &lanes, None);
    let m = result.unwrap();
    assert_eq!(
        m.plan.config,
        map_mem(&c, 12, &recv, &lanes).unwrap().plan.config
    );
    assert_eq!(report.sites, Some(2));
    assert_eq!(
        report.failures,
        [MapFailure {
            sites: 1,
            cause: MapError::Registers {
                vars: 26,
                consts: 7,
                temps: 4
            },
        }]
    );
    check_traffic(&m, &report);
    assert!(
        report
            .to_json()
            .contains(r#""cause":"registers","vars":26,"consts":7,"temps":4"#)
    );
}

#[test]
fn exhausted_and_unsupported_mappings_preserve_the_original_error() {
    let wide = lifted("kernels::q16::wrap_angle");
    let c = wide.checked().unwrap();
    let lanes = [vec![vec![1]]];
    let (result, report) = map_with_telemetry(&c, 0, &[0], &lanes, None);
    let error = map(&c, &[0], &lanes).unwrap_err();
    assert_eq!(result.unwrap_err(), error);
    assert_eq!(report.sites, None);
    assert!(report.stages.is_empty());
    assert_eq!(report.failures[0].cause, error);
    assert_eq!(
        report.failures.iter().map(|f| f.sites).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );

    let (_, module) = example("memory/park_wake");
    let c = wf::check(&module).unwrap();
    let (result, report) = map_with_telemetry(&c, 0, &[0], &lanes, None);
    assert_eq!(
        result.unwrap_err(),
        MapError::Unsupported(Unsupported::Park)
    );
    assert_eq!(
        report.to_json(),
        r#"{"sites":null,"stages":[],"failures":[{"sites":1,"cause":"unsupported","form":"park"}]}"#
    );
}

#[test]
fn oversized_schedule_reports_the_measured_slot_count() {
    let ir = include_str!("../../../recant-lift/tests/data/clang_c99/kernels_rv32im.ll");
    let pop = recant_lift::lift_clang(ir, "popcnt").unwrap();
    let c = pop.checked().unwrap();
    let (result, report) = map_with_telemetry(&c, 0, &[0], &[vec![vec![7]]], None);
    assert_eq!(result.unwrap_err(), MapError::TooLong { ops: 4326 });
    assert_eq!(
        report.to_json(),
        r#"{"sites":null,"stages":[],"failures":[{"sites":1,"cause":"too_long","ops":4326}]}"#
    );
}

#[test]
fn compiled_kernel_profiles_drive_both_rail_models_against_baseline_a() {
    use recant_ast::runs::{Outcome, runs};
    use recant_energy::adiabatic::{Calibration, Clock, Family};
    use recant_energy::{default_set, estimate, scenario};
    use recant_engine::prices::Tables;
    use recant_mir::interp::{Ran, State, run_seen};
    use recant_mir::invert::Oriented;
    use recant_mir::ir::{Dir, FlagOp};

    let tables = Tables::committed().unwrap();
    let cmos = scenario::baseline_summary(&tables.inputs())
        .unwrap()
        .median_j_per_instr;
    let cal = Calibration::asap7();
    let params = default_set();
    for (name, expected, baseline) in [
        ("scoped/popcount", [97, 0, 0, 69], 0.6737921405670104),
        ("scoped/signed", [7, 0, 0, 1], 0.1621573835714286),
        ("dot_product", [4, 3, 0, 5], 1.18377542125),
        ("memory/burn", [1, 0, 1, 3], 3.733585955),
    ] {
        let (src, module) = example(name);
        let c = wf::check(&module).unwrap();
        let input = runs(&src).unwrap().remove(0);
        let state = State::flat(module.vars.len(), &input.start).unwrap();
        let mut counts = [0u64; 4];
        let end = run_seen(&c, Dir::Forward, input.fuel, input.budget, state, |step| {
            let i = match step.ran {
                Ran::Instr(Oriented::Update { .. } | Oriented::Swap { .. }) => {
                    usize::from(step.uncalled)
                }
                Ran::Instr(Oriented::Flag {
                    op: FlagOp::Burn, ..
                }) => 2,
                Ran::Instr(Oriented::Call { .. }) | Ran::End(_) => 3,
                other => panic!("unexpected {name} step {other:?}"),
            };
            counts[i] += 1;
        })
        .unwrap();
        assert_eq!(Outcome::Ok(end.words()), input.want);
        assert_eq!(counts, expected, "{name}");
        let [forward, uncompute, burn, control] = counts;
        let classes = [
            ("forward", forward),
            ("uncompute", uncompute),
            ("burn", burn),
            ("park", 0),
            ("memory", 0),
            ("control", control),
            ("io", 0),
        ];
        let profile = estimate(&params, &classes, "forward", None).unwrap();
        assert_eq!(profile.at[0].ratio.lo, baseline, "{name}");
        for family in [Family::Lal2, Family::S2lal] {
            let grid = Clock::Hertz(&[1e6, 10e6, 100e6]);
            let result = cal.sweep(family, &profile, cmos, grid).unwrap();
            assert_eq!(result.burn_j, cmos * burn as f64);
            assert_eq!(result.cmos_j, cmos * forward as f64);
            let active = if family == Family::Lal2 { 32 } else { 64 };
            let swing = (forward + uncompute) * active;
            let available = swing as f64 * cal.capacitance_f * cal.vdd_v.powi(2);
            for p in &result.points {
                assert!((p.switching_j + p.recovered_j - available).abs() < 1e-12 * available);
                assert_eq!(p.total_j, p.switching_j + p.leakage_j + result.burn_j);
                assert_eq!(p.ratio, p.total_j / result.cmos_j);
            }
            for w in result.points.windows(2) {
                assert!(w[0].switching_j < w[1].switching_j);
                assert!(w[0].recovery_efficiency > w[1].recovery_efficiency);
            }
        }
        assert_eq!(
            profile,
            estimate(&params, &classes, "forward", None).unwrap()
        );
    }
}

#[test]
fn failure_details_escape_json_control_characters() {
    let report = MapTelemetry {
        failures: vec![
            MapFailure {
                sites: 1,
                cause: MapError::Assert {
                    proc: "p\"\\\n".into(),
                },
            },
            MapFailure {
                sites: 2,
                cause: MapError::Shape("bad\trecord".into()),
            },
        ],
        ..MapTelemetry::default()
    };
    assert_eq!(
        report.to_json(),
        concat!(
            r#"{"sites":null,"stages":[],"failures":["#,
            r#"{"sites":1,"cause":"assert","proc":"p\u0022\u005c\u000a"},"#,
            r#"{"sites":2,"cause":"shape","message":"bad\u0009record"}]}"#
        )
    );
}
