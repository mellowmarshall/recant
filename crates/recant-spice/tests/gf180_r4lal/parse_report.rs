#![doc = "Log parser, split-divider energy, and deterministic report tests for GF180MCU R4LAL."]

use std::path::Path;

use recant_spice::gf180_r4lal::*;

fn sym_pdk() -> Gf180Pdk {
    Gf180Pdk::symbolic(Path::new("pdk/gf180mcuD/models/ngspice"))
}

fn nominal_tank_log(spec: &R4lalSpec) -> String {
    let checks = expected_check_count(spec);
    format!(
        "Circuit: * {}\n\
         r4_stop = 4.200000e-05\n\
         r4_bat_e = 1.610368e-10 from= 3.000000e-05 to= 4.000000e-05\n\
         r4_sus_e = 1.503647e-10 from= 3.000000e-05 to= 4.000000e-05\n\
         r4_drv_e = 1.822451e-11 from= 3.000000e-05 to= 4.000000e-05\n\
         r4_vdd_e = -1.181187e-11 from= 3.000000e-05 to= 4.000000e-05\n\
         r4_star_a = 9.503937e-01\n\
         r4_star_b = 9.505539e-01\n\
         r4_bat_a = {:.6e}\n\
         r4_bat_b = {:.6e}\n\
         r4_p0_min = -7.245874e-03\n\
         r4_p0_max = 1.910637e+00\n\
         r4_p1_min = -6.800000e-03\n\
         r4_p1_max = 1.909000e+00\n\
         r4_p2_min = -7.200000e-03\n\
         r4_p2_max = 1.910200e+00\n\
         r4_p3_min = -6.900000e-03\n\
         r4_p3_max = 1.909500e+00\n\
         r4_err_max = 4.932706e-04\n\
         r4_checks = {checks}\n\
         ngspice-45.2 done\n",
        r4lal_title(spec),
        spec.vdd_v,
        spec.vdd_v
    )
}

#[test]
fn parser_rejects_window_swap_overflow_negative_errors_and_bad_logs() {
    let spec = R4lalSpec::nominal_1p9v_q80();
    let valid_log = nominal_tank_log(&spec);
    let m = parse_r4lal_log(&spec, &valid_log).unwrap();
    assert!(m.is_passing(&spec));
    assert!((m.battery_fj_per_op - 62.905).abs() < 0.01);
    assert!(m.delta_star_fj_per_op.unwrap().abs() < 0.01);

    let mut swapped_win = spec.clone();
    swapped_win.measure_start_cycle = 39;
    assert_eq!(
        parse_r4lal_log(&swapped_win, &valid_log),
        Err(Gf180Error::InvalidLog)
    );

    let mut swapped_temp = spec.clone();
    swapped_temp.temp_c = 125.0;
    assert_eq!(
        parse_r4lal_log(&swapped_temp, &valid_log),
        Err(Gf180Error::InvalidLog)
    );

    assert_eq!(
        parse_r4lal_log(&spec, &valid_log.replace("4.200000e-05", "4.196000e-05")),
        Err(Gf180Error::InvalidMeasurement("r4_stop"))
    );
    assert_eq!(
        parse_r4lal_log(&spec, &valid_log.replace("4.200000e-05", "1.000000e+01")),
        Err(Gf180Error::InvalidMeasurement("r4_stop"))
    );
    assert_eq!(
        parse_r4lal_log(&spec, &valid_log.replace("1.822451e-11", "1.0e300")),
        Err(Gf180Error::InvalidMeasurement("r4_drv_e"))
    );
    assert_eq!(
        parse_r4lal_log(
            &spec,
            &valid_log.replace("r4_checks = 384", "r4_checks = 0.51")
        ),
        Err(Gf180Error::InvalidMeasurement("r4_checks"))
    );
    assert_eq!(
        parse_r4lal_log(&spec, &valid_log.replace("4.932706e-04", "-1.0")),
        Err(Gf180Error::InvalidMeasurement("r4_err_max"))
    );
    assert_eq!(
        parse_r4lal_log(&spec, &valid_log.replace("-7.245874e-03", "20.0")),
        Err(Gf180Error::InvalidMeasurement("r4_p_range"))
    );
    assert_eq!(
        parse_r4lal_log(&spec, &format!("{valid_log}Error on line 24: bad data\n")),
        Err(Gf180Error::InvalidLog)
    );
    assert_eq!(
        parse_r4lal_log(&spec, &format!("{valid_log}Error opening circuit file\n")),
        Err(Gf180Error::InvalidLog)
    );
    assert!(
        parse_r4lal_log(
            &spec,
            &format!(
                "{valid_log}Error opening code model \"/usr/lib/x86_64-linux-gnu/ngspice/analog.cm\"\n\
                 Error: Library /usr/lib/x86_64-linux-gnu/ngspice/analog.cm couldn't be loaded!\n"
            )
        )
        .is_ok()
    );
    assert_eq!(
        parse_r4lal_log(
            &spec,
            &valid_log.replace("ngspice-45.2 done", "r4_extra = 1.0\nngspice-45.2 done")
        ),
        Err(Gf180Error::InvalidLog)
    );
    assert_eq!(
        parse_r4lal_log(
            &spec,
            &valid_log.replace("to= 4.000000e-05", "to= 3.900000e-05")
        ),
        Err(Gf180Error::InvalidMeasurement("r4_bat_e"))
    );

    let mut missing_star = m;
    missing_star.delta_star_fj_per_op = None;
    assert!(!missing_star.is_passing(&spec));

    let cmos = CmosControlSpec::nominal("cmos_1p2v", 1.2);
    let cm_log = format!(
        "Circuit: * {}\ncm_stop = 1.400000e-05\n\
         cm_vdd_e = 2.980000e-12 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_ck_e = 4.000000e-15 from= 2.250000e-06 to= 1.125000e-05\n\
         cm_err_max = 1.0e-4\nngspice-45.2 done\n",
        cmos_title(&cmos)
    );
    assert!(parse_cmos_log(&cmos, &cm_log).unwrap().is_passing(&cmos));
    assert_eq!(
        parse_cmos_log(&cmos, &cm_log.replace("1.0e-4", "-0.9")),
        Err(Gf180Error::InvalidMeasurement("cm_err_max"))
    );
    assert_eq!(
        parse_cmos_log(&cmos, &cm_log.replace("4.000000e-15", "1.0e300")),
        Err(Gf180Error::InvalidMeasurement("cm_ck_e"))
    );
    let mut cmos_hot = cmos.clone();
    cmos_hot.temp_c = 125.0;
    assert_eq!(
        parse_cmos_log(&cmos_hot, &cm_log),
        Err(Gf180Error::InvalidLog)
    );

    let mut mc_spec = R4lalSpec::ideal_1x("mc_chk", 1.9, Corner::Ss, -40.0, 5);
    mc_spec.mc_seed = Some(99);
    let mc_hdr = format!("Circuit: * {}\n", r4lal_title(&mc_spec));
    let mc_body = format!(
        "r4_stop = 6.000000e-06\nr4_bat_e = 1.000000e-13 from= 2.000000e-06 to= 5.000000e-06\n\
         r4_p0_min = 0.0\nr4_p0_max = 1.9\nr4_p1_min = 0.0\nr4_p1_max = 1.9\n\
         r4_p2_min = 0.0\nr4_p2_max = 1.9\nr4_p3_min = 0.0\nr4_p3_max = 1.9\n\
         r4_err_max = 1.0e-3\nr4_checks = {}\nngspice-45.2 done\n",
        expected_check_count(&mc_spec)
    );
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
fn report_is_deterministic_escaped_normalized_and_honest_about_execution() {
    let pdk = sym_pdk();
    let mut suite = evaluate_suite(
        &[R4lalSpec::nominal_1p9v_q80(), R4lalSpec::nominal_1p8v_q80()],
        &[CmosControlSpec::nominal("cmos_1p2v", 1.2)],
        &pdk,
        false,
    )
    .unwrap();
    let j1 = suite_to_json(&suite);
    assert_eq!(j1, suite_to_json(&suite));
    assert!(j1.contains(SCHEMA));
    assert!(j1.contains(OFFLINE_PROVENANCE));
    assert!(!j1.contains(SPICE_PROVENANCE));
    assert!(j1.contains(READINESS_STATUS));
    assert!(j1.contains("\"freq_hz\""));
    for c in HARDWARE_READINESS_CAVEATS {
        assert!(j1.contains(c));
    }
    let m1 = suite_to_markdown(&suite);
    assert_eq!(m1, suite_to_markdown(&suite));
    assert!(m1.contains("Freq (MHz)"));
    assert!(m1.contains(OFFLINE_PROVENANCE));
    assert!(!suite.all_live_passed());

    let row = suite.r4lal.get_mut("r4lal_q2_1p9v_q80").unwrap();
    row.spec.name = "bad|row\\<x>\nname".into();
    row.metrics = Some(R4lalMetrics {
        battery_fj_per_op: f64::INFINITY,
        sustainer_fj_per_op: Some(1.0),
        driver_fj_per_op: Some(1.0),
        logic_rail_fj_per_op: Some(0.0),
        delta_star_fj_per_op: Some(-0.0),
        clock_min_v: 0.0,
        clock_max_v: 1.9,
        max_logic_err_v: -0.0,
        logic_checks: expected_check_count(&row.spec),
        reverse_mirror_err_v: None,
        pause_drift_v: None,
    });
    let md = suite_to_markdown(&suite);
    assert!(md.contains("bad\\|row\\\\&lt;x&gt; name"));
    assert!(!md.contains("-0.000"));
    assert!(!md.contains("inf"));
    assert!(!md.contains("NaN"));
    assert!(md.contains(SPICE_PROVENANCE));
}
