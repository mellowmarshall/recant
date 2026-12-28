#![doc = "GF180MCU PDK, R4LAL-Q2 deck generation, log parsing, and live ngspice 45.2 signoff tests."]

use std::f64::consts::PI;
use std::path::Path;

use recant_spice::gf180_r4lal::*;

fn sym_pdk() -> Gf180Pdk {
    Gf180Pdk::symbolic(Path::new("pdk/gf180mcuD/models/ngspice"))
}

#[test]
fn sha256_matches_nist_vectors_and_pdk_locator_checks_digests() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    let tmp = std::env::temp_dir().join(format!("recant-gf180-pdk-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(
        Gf180Pdk::locate_in(&tmp),
        Err(Gf180Error::PdkMissing("design.ngspice"))
    );
    let model_dir = tmp.join(PDK_REL_DIR);
    std::fs::create_dir_all(&model_dir).unwrap();
    std::fs::write(model_dir.join("design.ngspice"), b"corrupt").unwrap();
    assert!(matches!(
        Gf180Pdk::locate_in(&tmp),
        Err(Gf180Error::PdkChecksumMismatch {
            file: "design.ngspice",
            ..
        })
    ));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn device_syntax_guards_gf180_subckt_multiplicity_trap() {
    assert_eq!(
        DeviceSyntax::select(1, false),
        Ok(DeviceSyntax::SubcktMismatch)
    );
    assert_eq!(
        DeviceSyntax::select(1, true),
        Ok(DeviceSyntax::SubcktMismatch)
    );
    assert_eq!(
        DeviceSyntax::select(128, false),
        Ok(DeviceSyntax::DirectModelScaled)
    );
    assert_eq!(
        DeviceSyntax::select(128, true),
        Err(Gf180Error::InvalidParameter(
            "mismatch requires unit multiplicity"
        ))
    );
    assert_eq!(
        DeviceSyntax::select(0, false),
        Err(Gf180Error::InvalidParameter("ring multiplicity"))
    );
}

#[test]
fn ring_topology_counts_and_reversible_period_3_orbit() {
    for word in 0..8u8 {
        let w = unpack_word(word);
        assert_eq!(swap_a(swap_a(w)), w);
        assert_eq!(swap_b(swap_b(w)), w);
    }
    assert_eq!(
        expected_word(5, 0, 0, R4lalTopology::DualFredkin),
        [1, 0, 1]
    );
    assert_eq!(
        expected_word(5, 0, 2, R4lalTopology::DualFredkin),
        [1, 1, 0]
    );
    assert_eq!(
        expected_word(5, 1, 0, R4lalTopology::DualFredkin),
        [0, 1, 1]
    );
    assert_eq!(
        expected_word(5, 2, 0, R4lalTopology::DualFredkin),
        [1, 1, 0]
    );
    assert_eq!(
        expected_word(5, 3, 0, R4lalTopology::DualFredkin),
        [1, 0, 1]
    );

    let q1 = emit_r4lal_ring(
        R4lalTopology::SingleFredkin,
        DeviceSyntax::SubcktMismatch,
        1,
        5.0,
        5,
        "data",
    );
    assert_eq!(q1.fet_count, 432);
    assert_eq!(q1.nodes.len(), 56);

    let q2 = emit_r4lal_ring(
        R4lalTopology::DualFredkin,
        DeviceSyntax::DirectModelScaled,
        128,
        5.0,
        5,
        "data",
    );
    assert_eq!(q2.fet_count, 544);
    assert_eq!(q2.nodes.len(), 64);
    assert!(q2.lines.contains("M1 "));
    assert!(q2.lines.contains(" m=128\n"));
    assert!(!q2.lines.contains("\nX"));

    let (_cmos_body, cmos_fets, _, _) = emit_cmos_control(5.0, 5);
    assert_eq!(cmos_fets, 140);
}

#[test]
fn series_foster_synthesis_resonates_at_fundamental_and_third_harmonic() {
    let spec = R4lalSpec::nominal_1p9v_q80();
    let tank = TankSpec::nominal_q80();
    let phases = spec.synthesize_tanks(tank).unwrap();
    let (c1_1x, c3_1x) = spec.topology.calibrated_phase_caps_f();
    let w = 2.0 * PI * spec.freq_hz;
    for k in 0..4 {
        let ph = phases[k];
        let c1 = spec.rings as f64 * c1_1x[k] + tank.pad_cap_f;
        let c3 = spec.rings as f64 * c3_1x[k] + tank.pad_cap_f;
        let x1 = w * ph.l1_h + (w * ph.l3_h) / (1.0 - w * w * ph.l3_h * ph.c3t_f);
        let x3 = 3.0 * w * ph.l1_h + (3.0 * w * ph.l3_h) / (1.0 - 9.0 * w * w * ph.l3_h * ph.c3t_f);
        assert!((x1 * w * c1 - 1.0).abs() < 1e-9);
        assert!((x3 * 3.0 * w * c3 - 1.0).abs() < 1e-9);
    }
    let mut rf_spec = R4lalSpec::nominal_1p9v_q80();
    rf_spec.freq_hz = 3.0e6;
    let rf_tank = TankSpec {
        inductor_q: 150.0,
        rf_srf_hz: Some(25.0e6),
        pulse_width_s: 14.0e-9,
        ..TankSpec::nominal_q80()
    };
    let rf_phases = rf_spec.synthesize_tanks(rf_tank).unwrap();
    assert!(rf_phases[0].l1_h < 45.0e-6 && rf_phases[1].l1_h < 60.0e-6);
    assert!(rf_phases[0].rp1_ohm.is_some() && rf_phases[0].cpar1_f.is_some());
}

#[test]
fn decks_are_deterministic_bounded_and_free_of_initial_conditions() {
    let pdk = sym_pdk();
    let spec = R4lalSpec::nominal_1p9v_q80();
    let a = build_r4lal_deck(&spec, &pdk).unwrap();
    let b = build_r4lal_deck(&spec, &pdk).unwrap();
    assert_eq!(a, b);
    assert!(a.len() <= MAX_DECK_BYTES);
    let lower = a.to_ascii_lowercase();
    assert!(!lower.contains(".ic"));
    assert!(!lower.contains(" ic="));
    assert!(!lower.contains(" uic"));
    assert!(!lower.contains(".nodeset"));
    assert_eq!(a.lines().filter(|l| l.starts_with("Vbat ")).count(), 1);
    assert!(a.contains("Cstar vstar 0 "));
    assert!(a.contains("Ctop vstar bat "));
    assert!(a.ends_with("quit\n.endc\n.end\n"));
    assert!(!a.contains("echo "));

    let mut mc = R4lalSpec::ideal_1x("mc_ss", 1.9, Corner::Ss, -40.0, 5);
    mc.mc_seed = Some(269901);
    let mc_deck = build_r4lal_deck(&mc, &pdk).unwrap();
    assert!(mc_deck.contains("sw_stat_mismatch=1"));
    assert!(mc_deck.contains("set rndseed=269901\nmc_source\n"));
    assert!(mc_deck.contains("X1 "));

    let cmos = CmosControlSpec::nominal("cmos_1p2v", 1.2);
    let cm_deck = build_cmos_deck(&cmos, &pdk).unwrap();
    assert_eq!(cm_deck, build_cmos_deck(&cmos, &pdk).unwrap());
    assert!(cm_deck.contains("meas tran cm_vdd_e"));
    assert!(cm_deck.ends_with("quit\n.endc\n.end\n"));
}

#[test]
fn reject_out_of_domain_parameters_and_tampered_logs() {
    let pdk = sym_pdk();
    let mut bad = R4lalSpec::nominal_1p9v_q80();
    bad.vdd_v = f64::NAN;
    assert_eq!(
        build_r4lal_deck(&bad, &pdk),
        Err(Gf180Error::InvalidParameter("vdd_v"))
    );
    bad = R4lalSpec::nominal_1p9v_q80();
    bad.rings = MAX_RINGS + 1;
    assert_eq!(
        build_r4lal_deck(&bad, &pdk),
        Err(Gf180Error::InvalidParameter("rings"))
    );
    bad = R4lalSpec::nominal_1p9v_q80();
    bad.mc_seed = Some(7);
    assert_eq!(
        build_r4lal_deck(&bad, &pdk),
        Err(Gf180Error::InvalidParameter(
            "mismatch requires unit multiplicity"
        ))
    );
    bad = R4lalSpec::nominal_1p9v_q80();
    bad.init_word = 8;
    assert_eq!(
        build_r4lal_deck(&bad, &pdk),
        Err(Gf180Error::InvalidParameter("init_word"))
    );

    let spec = R4lalSpec::nominal_1p9v_q80();
    let valid_log = format!(
        "Circuit: * {}\n\
         r4_stop = 4.200000e-05\n\
         r4_bat_e = 1.610368e-10\n\
         r4_sus_e = 1.503647e-10\n\
         r4_drv_e = 1.822451e-11\n\
         r4_vdd_e = -1.181187e-11\n\
         r4_star_a = 9.503937e-01\n\
         r4_star_b = 9.505539e-01\n\
         r4_p0_min = -7.245874e-03\n\
         r4_p0_max = 1.910637e+00\n\
         r4_p1_min = -6.800000e-03\n\
         r4_p1_max = 1.909000e+00\n\
         r4_p2_min = -7.200000e-03\n\
         r4_p2_max = 1.910200e+00\n\
         r4_p3_min = -6.900000e-03\n\
         r4_p3_max = 1.909500e+00\n\
         r4_err_max = 4.932706e-04\n\
         r4_checks = 384\n\
         ngspice-45.2 done\n",
        r4lal_title(&spec)
    );
    let m = parse_r4lal_log(&spec, &valid_log).unwrap();
    assert!(m.is_passing(&spec));
    assert!((m.battery_fj_per_op - 62.905).abs() < 0.01);
    assert!(m.delta_star_fj_per_op.unwrap().abs() < 0.01);

    assert_eq!(
        parse_r4lal_log(&spec, &valid_log.replace("ngspice-45.2 done", "")),
        Err(Gf180Error::InvalidLog)
    );
    assert_eq!(
        parse_r4lal_log(&spec, &valid_log.replace("4.200000e-05", "1.000000e-05")),
        Err(Gf180Error::InvalidMeasurement("r4_stop"))
    );

    let mut mc_spec = R4lalSpec::ideal_1x("mc_chk", 1.9, Corner::Ss, -40.0, 5);
    mc_spec.mc_seed = Some(99);
    let mc_hdr = format!("Circuit: * {}\n", r4lal_title(&mc_spec));
    let mc_body = "r4_stop = 6.000000e-06\nr4_bat_e = 1.000000e-13\n\
         r4_p0_min = 0.0\nr4_p0_max = 1.9\nr4_p1_min = 0.0\nr4_p1_max = 1.9\n\
         r4_p2_min = 0.0\nr4_p2_max = 1.9\nr4_p3_min = 0.0\nr4_p3_max = 1.9\n\
         r4_err_max = 1.0e-3\nr4_checks = 64\nngspice-45.2 done\n";
    assert_eq!(
        parse_r4lal_log(&mc_spec, &format!("{mc_hdr}{mc_body}")),
        Err(Gf180Error::InvalidLog)
    );
    assert!(parse_r4lal_log(&mc_spec, &format!("{mc_hdr}{mc_hdr}{mc_body}")).is_ok());
    assert_eq!(
        parse_r4lal_log(&mc_spec, &format!("{mc_hdr}{mc_hdr}{mc_hdr}{mc_body}")),
        Err(Gf180Error::InvalidLog)
    );
}

#[test]
fn report_json_and_markdown_are_deterministic_and_include_pre_tapeout_caveats() {
    let pdk = sym_pdk();
    let suite = evaluate_suite(
        &[R4lalSpec::nominal_1p9v_q80(), R4lalSpec::nominal_1p8v_q80()],
        &[CmosControlSpec::nominal("cmos_1p2v", 1.2)],
        &pdk,
        false,
    )
    .unwrap();
    let j1 = suite_to_json(&suite);
    let j2 = suite_to_json(&suite);
    assert_eq!(j1, j2);
    assert!(j1.contains(SCHEMA));
    assert!(j1.contains(SPICE_PROVENANCE));
    assert!(j1.contains(READINESS_STATUS));
    for c in HARDWARE_READINESS_CAVEATS {
        assert!(j1.contains(c));
    }
    let m1 = suite_to_markdown(&suite);
    assert_eq!(m1, suite_to_markdown(&suite));
    assert!(m1.contains("r4lal_q2_1p9v_q80"));
    assert!(m1.contains("cmos_1p2v"));
    for row in suite.r4lal.values() {
        assert_eq!(row.verdict(), Gf180SignoffVerdict::NotRun);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn live_gf180_pdk_corners_reversal_retention_and_mc() {
    let pdk = Gf180Pdk::locate().unwrap();
    assert!(pdk.design.is_file() && pdk.models.is_file());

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

    let mut energies = Vec::new();
    for seed in [269901u32, 269902, 269903] {
        let mut mc = R4lalSpec::ideal_1x(&format!("mc_{seed}"), 1.9, Corner::Ss, -40.0, 5);
        mc.mc_seed = Some(seed);
        let mm = run_r4lal_ngspice(&mc).unwrap();
        assert!(mm.is_passing(&mc), "seed {seed}: {mm:?}");
        energies.push(mm.battery_fj_per_op);
    }
    let spread = energies.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - energies.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(
        spread > 1e-3,
        "MC seeds produced zero variance: {energies:?}"
    );
    recant_spice::ngspice::assert_budget_kept();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn live_gf180_single_battery_zero_ic_coupled_tank_beats_cmos() {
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
    let suite = evaluate_suite(
        &[R4lalSpec::nominal_1p9v_q80(), rf_3mhz],
        &[
            CmosControlSpec::nominal("cmos_1p2v", 1.2),
            CmosControlSpec::nominal("cmos_1p9v", 1.9),
            CmosControlSpec::nominal("cmos_2p5v", 2.5),
        ],
        &pdk,
        true,
    )
    .unwrap();
    for row in suite.r4lal.values() {
        assert_eq!(
            row.verdict(),
            Gf180SignoffVerdict::Pass,
            "{:?}",
            row.metrics
        );
    }
    for row in suite.cmos.values() {
        assert_eq!(
            row.verdict(),
            Gf180SignoffVerdict::Pass,
            "{:?}",
            row.metrics
        );
    }
    let e_q80 = suite.r4lal["r4lal_q2_1p9v_q80"]
        .metrics
        .unwrap()
        .battery_fj_per_op;
    let e_rf = suite.r4lal["r4lal_q2_1p9v_3mhz_toroid"]
        .metrics
        .unwrap()
        .battery_fj_per_op;
    let e_cmos_1p2 = suite.cmos["cmos_1p2v"].metrics.unwrap().total_fj_per_op;
    let e_cmos_1p9 = suite.cmos["cmos_1p9v"].metrics.unwrap().total_fj_per_op;
    assert!(e_q80 < e_cmos_1p2 && e_rf < e_cmos_1p2);
    assert!(e_q80 * 4.0 < e_cmos_1p9);
    recant_spice::ngspice::assert_budget_kept();
}
