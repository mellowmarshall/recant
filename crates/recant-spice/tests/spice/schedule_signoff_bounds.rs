use recant_spice::ngspice;
use recant_spice::schedule_signoff::{
    EmittedDeck, ScheduleCandidate, SignoffBenchmark, SignoffError, analyze_candidate, emit_deck,
    parse::MAX_STORED_ENERGY_DRIFT_RATIO, parse_spice_measurements, ripple_carry_adder_2lal,
    run_benchmark_analytical,
};

#[test]
fn phase_crossings_require_a_warmup_cycle_and_two_window_cycles() {
    let mut bench = ripple_carry_adder_2lal();
    bench.sim_cycles = 2;
    bench.steady_window_cycles = 1;
    assert!(matches!(
        bench.validate(),
        Err(SignoffError::InvalidParameter {
            field: "sim_cycles",
            ..
        })
    ));
    bench.sim_cycles = 3;
    assert!(matches!(
        bench.validate(),
        Err(SignoffError::InvalidParameter {
            field: "steady_window_cycles",
            ..
        })
    ));
    bench.steady_window_cycles = 2;
    let deck = emit_deck(&bench, &bench.candidates[1]).expect("minimum valid window");
    let crossing = deck
        .deck
        .lines()
        .find(|line| line.starts_with(".meas tran tc_a0 "))
        .unwrap();
    let delay = crossing
        .split_whitespace()
        .find_map(|s| s.strip_prefix("td="))
        .unwrap();
    assert!((delay.parse::<f64>().unwrap() * bench.tank.freq_hz - 0.75).abs() < 1e-9);
}

#[test]
fn empty_edition_is_invalid() {
    let mut bench = ripple_carry_adder_2lal();
    bench.edition = "  ".into();
    assert!(matches!(
        bench.validate(),
        Err(SignoffError::InvalidParameter {
            field: "edition",
            ..
        })
    ));
}

#[test]
fn high_loss_schedules_retain_their_analytical_ranking() {
    let mut bench = ripple_carry_adder_2lal();
    bench.tank.r_coil_ohm = 400.0;
    let report = run_benchmark_analytical(&bench).expect("high loss");
    let unb = &report.candidates[0].analytical;
    let bal = &report.candidates[1].analytical;
    assert!(bal.analytical_eta_recovery < 0.0);
    assert!(unb.analytical_eta_recovery < bal.analytical_eta_recovery);
    assert!(report.ranking.analytical_beats_unbalanced);

    bench.tank.vdd_v = 1e-200;
    assert!(matches!(
        analyze_candidate(&bench, &bench.candidates[0]),
        Err(SignoffError::InvalidParameter {
            field: "analytical_eta_recovery",
            ..
        })
    ));
}

fn replace_measurement(raw: &str, key: &str, value: f64) -> String {
    let line = raw
        .lines()
        .find(|line| {
            line.split_once('=')
                .is_some_and(|(name, _)| name.trim() == key)
        })
        .expect("measurement present");
    raw.replacen(line, &format!("{key} = {value:e}"), 1)
}

pub(super) fn check_measurements(
    bench: &SignoffBenchmark,
    candidate: &ScheduleCandidate,
    deck: &EmittedDeck,
    raw: &str,
) {
    assert_eq!(MAX_STORED_ENERGY_DRIFT_RATIO, 0.01);
    let parse = |output: &str| parse_spice_measurements(bench, candidate, deck, output);
    parse(raw).expect("valid telemetry before corruption");
    let avg = ngspice::values(raw)["i_sup_avg"];
    let current = "i_sup_avg/peak/rms";
    for (key, value, expected) in [
        ("i_sup_avg", 0.0, current),
        ("i_sup_avg", -avg, current),
        ("i_sup_peak", 0.0, current),
        ("i_sup_peak", -avg, current),
        ("i_sup_peak", 0.998 * avg, current),
        ("i_sup_rms", 0.0, current),
        ("i_sup_rms", -avg, current),
        ("i_sup_rms", 0.998 * avg, current),
        ("e_cyc_1", 0.0, "e_cyc_1"),
        ("e_cyc_1", -1e-15, "e_cyc_1"),
        ("e_cyc_1", f64::NAN, "e_cyc_1"),
        ("e_hb_2", -1e-18, "e_hb_2"),
        ("e_hb_2", f64::INFINITY, "e_hb_2"),
        ("vt1_a0", 0.7, "stored_energy_drift_ratio"),
        ("e_sup", 1e-9, "eta_recovery"),
        ("e_sup", 1e308, "eta_recovery"),
    ] {
        assert_eq!(
            parse(&replace_measurement(raw, key, value)),
            Err(SignoffError::NonFiniteMeasurement {
                candidate: candidate.name.clone(),
                metric: expected.into(),
            }),
            "{key} = {value}"
        );
    }
    for key in ["i_sup_peak", "i_sup_rms"] {
        parse(&replace_measurement(raw, key, 0.999 * avg)).expect("current at tolerance");
    }
    parse(&replace_measurement(raw, "e_hb_2", 0.0)).expect("zero bridge loss");
}
