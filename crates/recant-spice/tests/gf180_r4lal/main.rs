#![doc = "GF180MCU PDK, R4LAL-Q2 deck generation, strict log parsing, and live ngspice 45.2 signoff tests."]

#[cfg(feature = "opt-in")]
mod live;
mod parse_report;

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
    let sym = Gf180Pdk::symbolic(&model_dir);
    assert!(matches!(
        evaluate_suite(
            &[R4lalSpec::ideal_1x("pin", 1.9, Corner::Typical, 27.0, 5)],
            &[],
            &sym,
            true
        ),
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
fn series_foster_and_rf_toroid_synthesis_hit_both_harmonics_and_srf() {
    for (freq_hz, q, srf_opt, pw) in [
        (1.0e6, 80.0, None, 40.0e-9),
        (3.0e6, 150.0, Some(25.0e6), 13.333e-9),
        (3.0e6, 150.0, Some(10.51e6), 13.333e-9),
    ] {
        let mut spec = R4lalSpec::nominal_1p9v_q80();
        spec.freq_hz = freq_hz;
        let tank = TankSpec {
            inductor_q: q,
            rf_srf_hz: srf_opt,
            pulse_width_s: pw,
            ..TankSpec::nominal_q80()
        };
        spec.drive = DriveKind::SingleBatterySplitDivider(tank);
        let phases = spec.synthesize_tanks(tank).unwrap();
        let (c1_1x, c3_1x) = spec.topology.calibrated_phase_caps_f();
        let w = 2.0 * PI * spec.freq_hz;
        for (k, ph) in phases.iter().enumerate() {
            let c1 = spec.rings as f64 * c1_1x[k] + tank.pad_cap_f;
            let c3 = spec.rings as f64 * c3_1x[k] + tank.pad_cap_f;
            let r1 = ph.reactance_ohm(freq_hz) * w * c1;
            let r3 = ph.reactance_ohm(3.0 * freq_hz) * 3.0 * w * c3;
            assert!((r1 - 1.0).abs() < 1e-4, "phase {k} f0 ratio {r1}");
            assert!((r3 - 1.0).abs() < 1e-4, "phase {k} 3f0 ratio {r3}");
            if let Some(srf) = srf_opt {
                let cpar = ph.cpar1_f.unwrap();
                let f_self = 1.0 / (2.0 * PI * (ph.l1_h * cpar).sqrt());
                assert!((f_self / srf - 1.0).abs() < 1e-6, "SRF mismatch {f_self}");
                assert!(ph.rp1_ohm.is_some() && ph.rp3_ohm.is_some());
            }
        }
    }
}

#[test]
fn decks_are_deterministic_bounded_zero_ic_saved_and_monotonic_pwl() {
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
    assert!(a.contains("\n.save v(bat) i(vbat) v(p0) v(p1) v(p2) v(p3) v(vstar)"));
    assert!(a.contains("meas tran r4_bat_a find v(bat)"));
    assert!(a.contains("meas tran r4_bat_b find v(bat)"));
    assert_eq!(a.lines().filter(|l| l.starts_with("Vbat ")).count(), 1);
    assert!(a.contains("Cstar vstar 0 "));
    assert!(a.contains("Ctop vstar bat "));
    assert!(a.ends_with("quit\n.endc\n.end\n"));
    assert!(!a.contains("echo "));

    let mut fine = R4lalSpec::nominal_1p9v_q80();
    fine.freq_hz = 250.0e3;
    fine.total_cycles = MAX_CYCLES;
    fine.drive = DriveKind::SingleBatterySplitDivider(TankSpec {
        shoulder_deg: 1.0800036,
        ..TankSpec::nominal_q80()
    });
    let fine_deck = build_r4lal_deck(&fine, &pdk).unwrap();
    for line in fine_deck.lines().filter(|l| l.starts_with("Vg")) {
        let pwl = line.split("PWL(").nth(1).unwrap().trim_end_matches(')');
        let toks: Vec<&str> = pwl.split_whitespace().collect();
        let mut prev_t: Option<f64> = None;
        for pair in toks.as_chunks::<2>().0 {
            let t: f64 = pair[0].parse().unwrap();
            if let Some(pt) = prev_t {
                assert!(t > pt, "non-increasing PWL timestamp {pt} -> {t}");
            }
            prev_t = Some(t);
        }
    }

    let mut mc = R4lalSpec::ideal_1x("mc_ss", 1.9, Corner::Ss, -40.0, 5);
    mc.mc_seed = Some(269901);
    let mc_deck = build_r4lal_deck(&mc, &pdk).unwrap();
    assert!(mc_deck.contains("sw_stat_mismatch=1"));
    assert!(mc_deck.contains("setseed 269901\nmc_source\n"));
    assert!(!mc_deck.contains("rndseed"));
    assert!(mc_deck.contains("X1 "));

    let cmos = CmosControlSpec::nominal("cmos_1p2v", 1.2);
    let cm_deck = build_cmos_deck(&cmos, &pdk).unwrap();
    assert_eq!(cm_deck, build_cmos_deck(&cmos, &pdk).unwrap());
    assert!(cm_deck.contains(".save v(vdd) i(vvdd) v(ref) i(vck) v(a0)"));
    assert!(cm_deck.contains("meas tran cm_vdd_e"));
    assert!(cm_deck.ends_with("quit\n.endc\n.end\n"));
}

#[test]
fn validator_rejects_malformed_windows_overlaps_and_budgets() {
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
    bad = R4lalSpec::nominal_1p9v_q80();
    bad.total_cycles = MAX_CYCLES + 1;
    assert_eq!(
        bad.validate(),
        Err(Gf180Error::InvalidParameter("total_cycles"))
    );

    bad = R4lalSpec::nominal_1p9v_q80();
    bad.measure_end_cycle = usize::MAX;
    assert_eq!(
        bad.validate(),
        Err(Gf180Error::InvalidParameter("measurement window"))
    );
    bad.measure_end_cycle = bad.total_cycles;
    assert_eq!(
        bad.validate(),
        Err(Gf180Error::InvalidParameter("measurement window"))
    );
    bad.measure_end_cycle = bad.total_cycles - 1;
    assert!(bad.validate().is_ok());

    bad = R4lalSpec::nominal_1p9v_q80();
    bad.measure_start_cycle = 1;
    assert_eq!(
        bad.validate(),
        Err(Gf180Error::InvalidParameter(
            "tank measurement start requires cycle >= 2"
        ))
    );

    bad = R4lalSpec::nominal_1p9v_q80();
    bad.freq_hz = 100.0e3;
    assert_eq!(bad.validate(), Err(Gf180Error::InvalidParameter("freq_hz")));
    bad.freq_hz = 5.0e6;
    assert_eq!(bad.validate(), Err(Gf180Error::InvalidParameter("freq_hz")));

    bad = R4lalSpec::nominal_1p9v_q80();
    bad.freq_hz = 3.0e6;
    bad.drive = DriveKind::SingleBatterySplitDivider(TankSpec {
        shoulder_deg: 55.0,
        pulse_width_s: 60.0e-9,
        ..TankSpec::nominal_q80()
    });
    assert_eq!(
        bad.validate(),
        Err(Gf180Error::InvalidParameter("sustainer pulse overlap"))
    );

    bad = R4lalSpec::nominal_1p9v_q80();
    bad.freq_hz = 250.0e3;
    bad.total_cycles = MAX_CYCLES;
    bad.drive = DriveKind::SingleBatterySplitDivider(TankSpec {
        pulse_width_s: 5.0e-9,
        ..TankSpec::nominal_q80()
    });
    assert_eq!(
        bad.validate(),
        Err(Gf180Error::InvalidParameter("transient sample budget"))
    );

    let mut ideal = R4lalSpec::ideal_1x("pause_bad", 1.9, Corner::Ss, -40.0, 5);
    ideal.measure_start_cycle = 1;
    ideal.measure_end_cycle = 2;
    ideal.drive = DriveKind::IdealFlatTop {
        paired_skew_frac: 0.0,
        reverse_at_cycle: None,
        pause_injection_na: Some(100.0),
    };
    assert_eq!(
        ideal.validate(),
        Err(Gf180Error::InvalidParameter("pause measurement window"))
    );

    let mut rev = R4lalSpec::ideal_1x("rev_bad", 1.9, Corner::Typical, 27.0, 5);
    rev.drive = DriveKind::IdealFlatTop {
        paired_skew_frac: 0.0,
        reverse_at_cycle: Some(2),
        pause_injection_na: None,
    };
    assert_eq!(
        rev.validate(),
        Err(Gf180Error::InvalidParameter("reverse_at_cycle"))
    );

    let mut mc = R4lalSpec::ideal_1x("mc_zero", 1.9, Corner::Ss, -40.0, 5);
    mc.mc_seed = Some(0);
    assert_eq!(mc.validate(), Err(Gf180Error::InvalidParameter("mc_seed")));
    mc.mc_seed = Some(u32::MAX);
    assert_eq!(mc.validate(), Err(Gf180Error::InvalidParameter("mc_seed")));

    let mut too_long = R4lalSpec::ideal_1x("long_ideal", 1.9, Corner::Typical, 27.0, 5);
    too_long.total_cycles = MAX_IDEAL_CYCLES + 1;
    assert_eq!(
        too_long.validate(),
        Err(Gf180Error::InvalidParameter("total_cycles"))
    );
}
