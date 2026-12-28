#![doc = "Live dual-node (GF180MCU BSIM4 and ASAP7 7 nm BSIM-CMG OSDI) ngspice 45.2 opt-in verification tests for R4LAL-v2."]

use recant_spice::r4lal_v2::*;

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU & ASAP7 PDKs)"]
fn live_gf180_autonomous_oscillator_and_native_alu_cells_beat_matched_cmos() {
    let cmos_q2 = run_cmos_ref_ngspice(&CmosRefSpec::gf180_1p2v(AluCell::Q2Fredkin)).unwrap();
    let cmos_xor2 = run_cmos_ref_ngspice(&CmosRefSpec::gf180_1p2v(AluCell::Xor2Cnot)).unwrap();
    let cmos_maj = run_cmos_ref_ngspice(&CmosRefSpec::gf180_1p2v(AluCell::CuccaroMaj)).unwrap();
    assert!(cmos_q2.worst_rail_err_mv < 1.0);
    assert!(cmos_xor2.worst_rail_err_mv < 1.0);
    assert!(cmos_maj.worst_rail_err_mv < 1.0);

    let q2_spec = V2Spec::gf180_q2_auto_q80();
    let q2 = run_v2_ngspice(&q2_spec).unwrap();
    assert_eq!(q2.phase_slips, 0, "q2={q2:?}");
    assert_eq!(q2.bad_checks, 0, "q2={q2:?}");
    assert!(q2.energy_residual_pct < 0.15, "q2={q2:?}");
    assert!(
        cmos_q2.energy_fj_per_op / q2.battery_fj_per_op > 4.0,
        "cmos={} q2={q2:?}",
        cmos_q2.energy_fj_per_op
    );

    let xor2_spec = V2Spec::gf180_xor2_auto_q250();
    let xor2 = run_v2_ngspice(&xor2_spec).unwrap();
    assert_eq!(xor2.phase_slips, 0, "xor2={xor2:?}");
    assert_eq!(xor2.bad_checks, 0, "xor2={xor2:?}");
    assert!(xor2.energy_residual_pct < 0.15, "xor2={xor2:?}");
    assert!(
        cmos_xor2.energy_fj_per_op / xor2.battery_fj_per_op > 8.5,
        "cmos={} xor2={xor2:?}",
        cmos_xor2.energy_fj_per_op
    );

    let mut xor2_w0 = V2Spec::gf180_xor2_auto_q250();
    xor2_w0.label = "gf180_xor2_q80_w0".into();
    xor2_w0.copies = 128;
    xor2_w0.freq_hz = 1.0e6;
    xor2_w0.init_word = 0;
    if let ClockArchitecture::AutonomousStar {
        ref mut tank_q,
        ref mut pilot_copies,
        ..
    } = xor2_w0.clock
    {
        *tank_q = 80.0;
        *pilot_copies = 128;
    }
    let w0 = run_v2_ngspice(&xor2_w0).unwrap();
    assert_eq!(w0.phase_slips, 0);
    assert_eq!(w0.bad_checks, 0);
    assert!(w0.energy_residual_pct < 0.15, "w0={w0:?}");

    let maj_spec = V2Spec::gf180_maj_auto_q250();
    let maj = run_v2_ngspice(&maj_spec).unwrap();
    assert_eq!(maj.phase_slips, 0);
    assert_eq!(maj.bad_checks, 0);
    assert!(maj.energy_residual_pct < 0.15, "maj={maj:?}");
    assert!(cmos_maj.energy_fj_per_op / maj.battery_fj_per_op > 3.8);

    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + ASAP7 7 nm BSIM-CMG OSDI)"]
fn live_asap7_ghz_autonomous_oscillator_scales_across_q_and_2ghz() {
    let cmos_q2 = run_cmos_ref_ngspice(&CmosRefSpec::asap7_1ghz(AluCell::Q2Fredkin)).unwrap();
    let cmos_xor2 = run_cmos_ref_ngspice(&CmosRefSpec::asap7_1ghz(AluCell::Xor2Cnot)).unwrap();
    assert!(cmos_q2.worst_rail_err_mv < 1.0);
    assert!(cmos_xor2.worst_rail_err_mv < 1.0);

    let q2_1g = run_v2_ngspice(&V2Spec::asap7_q2_1ghz_q60()).unwrap();
    assert_eq!(q2_1g.phase_slips, 0);
    assert_eq!(q2_1g.bad_checks, 0);
    assert!(q2_1g.energy_residual_pct < 0.05);
    assert!(q2_1g.measured_freq_hz > 0.90e9);
    assert!(cmos_q2.energy_fj_per_op / q2_1g.battery_fj_per_op > 6.5);

    let xor2_1g = run_v2_ngspice(&V2Spec::asap7_xor2_1ghz_q60()).unwrap();
    assert_eq!(xor2_1g.phase_slips, 0);
    assert_eq!(xor2_1g.bad_checks, 0);
    assert!(xor2_1g.energy_residual_pct < 0.05);
    assert!(cmos_xor2.energy_fj_per_op / xor2_1g.battery_fj_per_op > 8.5);

    let xor2_2g = run_v2_ngspice(&V2Spec::asap7_xor2_2ghz_q60()).unwrap();
    assert_eq!(xor2_2g.phase_slips, 0);
    assert_eq!(xor2_2g.bad_checks, 0);
    assert!(xor2_2g.energy_residual_pct < 0.05);
    assert!(xor2_2g.measured_freq_hz > 1.85e9);
    assert!(cmos_xor2.energy_fj_per_op / xor2_2g.battery_fj_per_op > 3.5);

    let mut q2_q30 = V2Spec::asap7_q2_1ghz_q60();
    q2_q30.label = "asap7_q2_1ghz_q30".into();
    if let ClockArchitecture::AutonomousStar {
        ref mut tank_q,
        ref mut assist_units,
        ..
    } = q2_q30.clock
    {
        *tank_q = 30.0;
        *assist_units = 80;
    }
    let m_q30 = run_v2_ngspice(&q2_q30).unwrap();
    assert_eq!(m_q30.phase_slips, 0);
    assert_eq!(m_q30.bad_checks, 0);
    assert!(m_q30.energy_residual_pct < 0.05);
    assert!(cmos_q2.energy_fj_per_op / m_q30.battery_fj_per_op > 4.0);

    recant_spice::ngspice::assert_budget_kept();
}
