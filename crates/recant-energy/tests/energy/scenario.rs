//! Integration tests for calibrated orbital & 3D-stack scenarios and reports.

use recant_energy::calibrate::Inputs;
use recant_energy::measured::Table;
use recant_energy::scenario::{baseline_summary, compute_pick};
use recant_energy::scenario_report::report;

fn repo_inputs() -> (Table, Table, Table) {
    let dp = Table::parse(recant_energy::DATAPATH_TSV, "unit").expect("datapath tsv");
    let base = Table::parse(recant_energy::BASELINE_A_TSV, "workload").expect("baseline tsv");
    let bank_text = include_str!("../../model/bank_eta.tsv");
    let bank = Table::parse(bank_text, "kind").expect("bank tsv");
    (dp, base, bank)
}

#[test]
fn calibrated_scenarios_pin_ss125_3d_tid_and_seu_values() {
    let (dp, base, bank) = repo_inputs();
    let exch = Table::parse(recant_energy::EXCH_HIER_TSV, "point").expect("exch tsv");
    let inp = Inputs {
        datapath: &dp,
        baseline: &base,
        bank: &bank,
        assumed: recant_energy::ASSUMED,
        exch: &exch,
    };
    let b = baseline_summary(&inp).expect("baseline summary");
    assert!((b.clock_hz - 500e6).abs() < 1.0);
    assert_eq!(b.median_workload, "ekf_q16");
    assert!((b.median_j_per_instr * 1e12 - 19.22).abs() < 0.05);

    let md = report(&inp).expect("scenario report");
    let (ten, one) = md.split_once("## 3. `stage2-1MHz`").expect("1 MHz section");
    let ten = ten
        .split_once("## 2. `stage2-10MHz`")
        .expect("10 MHz section")
        .1;
    assert!(ten.contains("_Calibration: `CALIBRATED (gate-closed)`._"));
    assert!(!ten.contains("UNCALIBRATED (gate-open)"));
    assert!(one.contains("_Calibration: `UNCALIBRATED (gate-open)`._"));
    assert!(md.contains("§1's TID sweep is `UNCALIBRATED`"));
    assert!(md.contains("[SIM on I]"));
    assert!(md.contains("[Baseline A]"));
    assert!(md.contains("## 2. `stage2-10MHz`"));
    assert!(md.contains("## 3. `stage2-1MHz`"));

    // Pin SS 125 C end-matched E_cell & D ranges (not swapped hot factor).
    let sc10 = compute_pick(&inp, &b, 10e6, "stage2-10MHz").expect("10 MHz");
    let (_, _, lo10, hi10) = &sc10.orbital_thermal[2];
    assert!(
        (hi10.energy_multiplier_m - 11.29).abs() < 0.15
            && (lo10.energy_multiplier_m - 21.26).abs() < 0.25,
        "10 MHz SS 125 C M: {:.2}..{:.2}",
        hi10.energy_multiplier_m,
        lo10.energy_multiplier_m
    );
    let sc1 = compute_pick(&inp, &b, 1e6, "stage2-1MHz").expect("1 MHz");
    let (_, _, lo1, hi1) = &sc1.orbital_thermal[2];
    assert!(
        (hi1.energy_multiplier_m - 2.47).abs() < 0.10
            && (lo1.energy_multiplier_m - 4.51).abs() < 0.10,
        "1 MHz SS 125 C M: {:.2}..{:.2}",
        hi1.energy_multiplier_m,
        lo1.energy_multiplier_m
    );

    // Pin full static ring power > cell-only hold power.
    assert!(sc10.ring_total_w_per_bit > 3.0 * sc10.ring_cell_only_w_per_bit);
    assert!((sc10.seu_cases[0].1.let_threshold_mev_cm2_per_mg - 0.386).abs() < 0.002);

    // Pin 10 MHz TSV 8-tier skew, gain, solver eta_3d (C_L basis), and ledger eta_3d (C_T basis).
    let tsv8 = &sc10.stack_rows[7].1;
    let tsv8_eta_ledger = sc10.stack_eta_3d[7].1;
    assert_eq!(tsv8.tiers, 8);
    assert!((tsv8.max_tier_skew_deg - 0.2016).abs() < 0.002);
    assert!(
        (tsv8.eta_3d - 0.9820).abs() < 0.0005,
        "solver eta_3d {}",
        tsv8.eta_3d
    );
    assert!(
        (tsv8_eta_ledger - 0.9828).abs() < 0.0005,
        "ledger eta_3d {tsv8_eta_ledger}"
    );
    assert!(tsv8.per_tier[7].voltage_gain > 0.99);

    // Baseline A 4-tier CMOS stack exceeds 100 W/cm^2 thermal ceiling.
    let cmos_4t = sc10.stack_rows[2].2.cmos_stack_w_per_cm2;
    assert!(
        cmos_4t > 100.0,
        "expected 4T CMOS > 100 W/cm^2, got {cmos_4t}"
    );
}
