#![doc = "Live pinned GF180MCU BSIM4 + ngspice 45.2 opt-in verification tests."]

use recant_spice::gf180_r4lal::*;

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn live_gf180_pdk_tamper_corners_reversal_retention_and_reproducible_mc() {
    let pdk = Gf180Pdk::locate().unwrap();
    assert!(pdk.design.is_file() && pdk.models.is_file());

    let tamper_dir =
        std::env::temp_dir().join(format!("recant-gf180-tamper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tamper_dir);
    std::fs::create_dir_all(&tamper_dir).unwrap();
    let mut design_copy = std::fs::read(&pdk.design).unwrap();
    design_copy.extend_from_slice(b"\n* tamper\n");
    std::fs::write(tamper_dir.join("design.ngspice"), design_copy).unwrap();
    std::fs::copy(&pdk.models, tamper_dir.join("sm141064.ngspice")).unwrap();
    std::fs::copy(&pdk.bbox_models, tamper_dir.join("smbb000149.ngspice")).unwrap();
    let tampered = Gf180Pdk::symbolic(&tamper_dir);
    let runs_before = recant_spice::ngspice::audit().0;
    assert!(matches!(
        evaluate_suite(
            &[R4lalSpec::ideal_1x("tamper", 1.9, Corner::Typical, 27.0, 5)],
            &[],
            &tampered,
            true
        ),
        Err(Gf180Error::PdkChecksumMismatch {
            file: "design.ngspice",
            ..
        })
    ));
    assert_eq!(recant_spice::ngspice::audit().0, runs_before);
    let _ = std::fs::remove_dir_all(&tamper_dir);

    for (name, corner, temp) in [
        ("typ27", Corner::Typical, 27.0),
        ("ss_m40", Corner::Ss, -40.0),
        ("ff_125", Corner::Ff, 125.0),
    ] {
        let spec = R4lalSpec::ideal_1x(name, 1.9, corner, temp, 5);
        let m = run_r4lal_ngspice(&spec).unwrap();
        assert!(m.is_passing(&spec), "{name}: {m:?}");
        assert!(m.max_logic_err_v < 0.01, "{name}: {}", m.max_logic_err_v);
    }

    let mut rev = R4lalSpec::ideal_1x("rev_1p9", 1.9, Corner::Typical, 27.0, 5);
    rev.total_cycles = 7;
    rev.measure_start_cycle = 1;
    rev.measure_end_cycle = 3;
    rev.drive = DriveKind::IdealFlatTop {
        paired_skew_frac: 0.0,
        reverse_at_cycle: Some(4),
        pause_injection_na: None,
    };
    let mr = run_r4lal_ngspice(&rev).unwrap();
    assert!(mr.is_passing(&rev), "{mr:?}");
    assert!(mr.reverse_mirror_err_v.unwrap() < 0.12);

    let mut pause = R4lalSpec::ideal_1x("pause_ss", 1.9, Corner::Ss, -40.0, 5);
    pause.measure_start_cycle = 3;
    pause.measure_end_cycle = 5;
    pause.drive = DriveKind::IdealFlatTop {
        paired_skew_frac: 0.0,
        reverse_at_cycle: None,
        pause_injection_na: Some(100.0),
    };
    let mp = run_r4lal_ngspice(&pause).unwrap();
    assert!(mp.is_passing(&pause), "{mp:?}");
    assert!(mp.pause_drift_v.unwrap() < 0.19);

    let mut mc_a = R4lalSpec::ideal_1x("mc_269901", 1.9, Corner::Ss, -40.0, 5);
    mc_a.mc_seed = Some(269901);
    let m1 = run_r4lal_ngspice(&mc_a).unwrap();
    let m2 = run_r4lal_ngspice(&mc_a).unwrap();
    assert!(m1.is_passing(&mc_a), "{m1:?}");
    assert_eq!(m1, m2, "identical MC seed must reproduce identically");

    let mut mc_b = R4lalSpec::ideal_1x("mc_269902", 1.9, Corner::Ss, -40.0, 5);
    mc_b.mc_seed = Some(269902);
    let m3 = run_r4lal_ngspice(&mc_b).unwrap();
    assert!(m3.is_passing(&mc_b), "{m3:?}");
    assert!(
        (m3.battery_fj_per_op - m1.battery_fj_per_op).abs() > 1e-3,
        "distinct MC seeds must produce distinct samples: {m1:?} vs {m3:?}"
    );
    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn live_gf180_single_battery_zero_ic_coupled_tank_beats_matched_cmos() {
    let pdk = Gf180Pdk::locate().unwrap();
    let mut rf_3mhz = R4lalSpec::nominal_1p9v_q80();
    rf_3mhz.name = "r4lal_q2_1p9v_3mhz_toroid".into();
    rf_3mhz.freq_hz = 3.0e6;
    rf_3mhz.drive = DriveKind::SingleBatterySplitDivider(TankSpec {
        inductor_q: 150.0,
        rf_srf_hz: Some(25.0e6),
        sustainer_wn_um: 12.0,
        pulse_width_s: 13.333e-9,
        ..TankSpec::nominal_q80()
    });
    let mut cmos_3mhz = CmosControlSpec::nominal("cmos_1p2v_3mhz", 1.2);
    cmos_3mhz.freq_hz = 3.0e6;

    let suite = evaluate_suite(
        &[R4lalSpec::nominal_1p9v_q80(), rf_3mhz],
        &[
            CmosControlSpec::nominal("cmos_1p2v", 1.2),
            cmos_3mhz,
            CmosControlSpec::nominal("cmos_1p9v", 1.9),
            CmosControlSpec::nominal("cmos_2p5v", 2.5),
        ],
        &pdk,
        true,
    )
    .unwrap();
    assert!(suite.all_live_passed(), "{}", suite_to_markdown(&suite));

    let e_q80 = suite.r4lal["r4lal_q2_1p9v_q80"]
        .metrics
        .unwrap()
        .battery_fj_per_op;
    let rf_m = suite.r4lal["r4lal_q2_1p9v_3mhz_toroid"].metrics.unwrap();
    let e_cmos_1p2 = suite.cmos["cmos_1p2v"].metrics.unwrap().total_fj_per_op;
    let e_cmos_1p2_3mhz = suite.cmos["cmos_1p2v_3mhz"]
        .metrics
        .unwrap()
        .total_fj_per_op;
    let e_cmos_1p9 = suite.cmos["cmos_1p9v"].metrics.unwrap().total_fj_per_op;
    assert!(e_q80 < e_cmos_1p2);
    assert!(rf_m.battery_fj_per_op < e_cmos_1p2_3mhz);
    assert!(
        rf_m.max_logic_err_v < 0.03,
        "3 MHz RF err: {}",
        rf_m.max_logic_err_v
    );
    assert!(e_q80 * 4.0 < e_cmos_1p9);
    let json = suite_to_json(&suite);
    assert!(json.contains(SPICE_PROVENANCE));
    assert!(json.contains("\"execution_mode\": \"live\""));
    eprintln!("{}", suite_to_markdown(&suite));
    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn live_gf180_boundary_envelope_completes_within_wall_and_rss_budget() {
    let mut boundary = R4lalSpec::nominal_1p9v_q80();
    boundary.name = "r4lal_q2_boundary_250k_512_48".into();
    boundary.freq_hz = 250.0e3;
    boundary.rings = MAX_RINGS;
    boundary.total_cycles = MAX_CYCLES;
    boundary.measure_start_cycle = 36;
    boundary.measure_end_cycle = 46;
    let m = run_r4lal_ngspice(&boundary).unwrap();
    assert!(m.battery_fj_per_op.is_finite());
    assert_eq!(m.logic_checks, expected_check_count(&boundary));
    let (runs, bad) = recant_spice::ngspice::audit();
    assert!(runs >= 1 && bad.is_empty(), "audit failed: {runs}, {bad:?}");
    recant_spice::ngspice::assert_budget_kept();
}
