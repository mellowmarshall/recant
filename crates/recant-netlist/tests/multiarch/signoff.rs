//! End-to-end verdicts, coverage, structural timing and stable interchange.

use super::{compile, json};
use recant_netlist::equiv::{EquivMismatch, OpticalEligibility, verify_module};
use recant_netlist::kernels::{ADDER, XOR4};
use recant_netlist::signoff::{
    NETLIST_SIGNOFF_SCHEMA_VERSION, SignoffVerdict, build_netlist_signoff,
};
use recant_netlist::timing::PhaseLoadBudget;

#[test]
fn verified_targets_share_coverage_and_resources_with_timing() {
    let m = compile("a b\n\nprocedure main\n  b ^= a\n");
    let sign = || build_netlist_signoff(&m, 2, &[], PhaseLoadBudget::default());
    let pack = sign();
    assert_eq!(pack.verdict, SignoffVerdict::Pass);
    let report = verify_module(&m, 2, &[]).unwrap().report;
    assert_eq!(pack.equivalence.as_ref().unwrap(), &report);
    let doc = json::parse(&pack.to_json());
    assert_eq!(NETLIST_SIGNOFF_SCHEMA_VERSION, "1.0.0");
    assert_eq!(doc.field("schema_version").as_str(), "1.0.0");
    assert_eq!(doc.field("verdict").as_str(), "Pass");
    assert!(doc.field("equivalence_passed").as_bool());
    assert!(doc.field("reasons").as_arr().is_empty());
    assert_eq!(doc.field("resources"), &json::parse(&report.to_json()));
    let timing = doc.field("timing");
    let v = timing.field("verilog");
    assert_eq!(v.field("gate_count").as_i64(), 2);
    assert_eq!(v.field("critical_path_depth").as_i64(), 1);
    assert_eq!(v.field("wire_fanout").as_arr().len(), 6);
    assert_eq!(v.field("fanout_histogram").field("3").as_i64(), 2);
    let optical = timing.field("optical");
    assert_eq!(optical.field("column_depth").as_i64(), 1);
    assert_eq!(optical.field("beam_splitters").as_i64(), 4);
    let proxy = optical.field("analytical");
    assert_eq!(proxy.field("status").as_str(), "[I] UNCALIBRATED");
    assert!(proxy.field("propagation_latency_s").as_f64() > 0.0);
    assert!(proxy.field("tuning_energy_j").as_f64() > 0.0);
    for (family, phases, fets) in [("2LAL", 4, 104), ("S2LAL", 8, 168)] {
        let load = timing.field(family);
        assert_eq!(load.field("stage_depth").as_i64(), 1);
        assert!(load.field("imbalance_ratio").is_null());
        assert_eq!(load.field("empty_phases").as_arr().len(), phases - 1);
        let entries = load.field("phases").as_arr();
        assert_eq!(entries.len(), phases);
        assert_eq!(entries[1].field("phase").as_str(), "ph2");
        assert_eq!(entries[1].field("total_fets").as_i64(), fets);
        assert_eq!(entries[1].field("gate_count").as_i64(), 4);
    }
    let md = pack.to_markdown();
    assert!(md.contains(&report.to_markdown()));
    assert!(md.contains("| S2LAL | ph8 | 0 | 0 |"));
    assert!(md.contains("[I] UNCALIBRATED optical propagation latency"));
    let again = sign();
    assert_eq!(pack.to_json(), again.to_json());
    assert_eq!(md, again.to_markdown());
}

#[test]
fn nonlinear_optical_exclusion_preserves_structural_timing() {
    let m = ADDER.module().unwrap();
    let pack = build_netlist_signoff(
        &m,
        4,
        &[],
        PhaseLoadBudget {
            max_imbalance_ratio: Some(4.0),
            max_phase_fets: Some(594),
        },
    );
    assert_eq!(pack.verdict, SignoffVerdict::Pass);
    assert!(matches!(
        pack.equivalence.as_ref().unwrap().optical,
        OpticalEligibility::Ineligible { .. }
    ));
    let t = pack.timing.as_ref().unwrap();
    assert!(t.optical.mzi_count > 0 && t.optical.max_path_stages > 0);
    assert_eq!(t.s2lal.max_phase_load, 594);
    let md = pack.to_markdown();
    assert!(md.contains("nonlinear Toffoli"));
    assert!(md.contains("594 FETs per phase"));
}

#[test]
fn exceeded_budgets_keep_verified_resources_and_list_each_reason() {
    let m = XOR4.module().unwrap();
    let pack = build_netlist_signoff(
        &m,
        4,
        &[2],
        PhaseLoadBudget {
            max_imbalance_ratio: Some(2.0),
            max_phase_fets: Some(420),
        },
    );
    let SignoffVerdict::Fail(reasons) = &pack.verdict else {
        panic!("missing phase failure")
    };
    assert_eq!(reasons.len(), 5);
    assert!(reasons[0].contains("S2LAL imbalance undefined"));
    assert!(reasons[1].contains("ph2 load 432 FETs exceeds 420"));
    let doc = json::parse(&pack.to_json());
    assert_eq!(doc.field("verdict").as_str(), "Fail");
    assert_eq!(doc.field("budget").field("max_phase_fets").as_i64(), 420);
    assert!(doc.field("equivalence_passed").as_bool());
    assert_eq!(doc.field("resources").field("vectors").as_i64(), 256);
    let md = pack.to_markdown();
    for (i, reason) in reasons.iter().enumerate() {
        assert_eq!(doc.field("reasons").as_arr()[i].as_str(), reason);
        assert!(md.contains(reason));
    }
}

#[test]
fn functional_failures_never_advertise_verified_counts() {
    let m = compile("a b\n\nprocedure main\n  b += a;\n  burn a\n");
    let pack = build_netlist_signoff(&m, 2, &[], PhaseLoadBudget::default());
    assert!(matches!(
        pack.equivalence,
        Err(EquivMismatch::NonReversible { .. })
    ));
    assert!(matches!(pack.verdict, SignoffVerdict::Fail(_)));
    let doc = json::parse(&pack.to_json());
    assert!(!doc.field("equivalence_passed").as_bool());
    assert!(doc.field("reasons").as_arr()[0].as_str().contains("burn"));
    assert!(doc.field("resources").is_null() && doc.field("timing").is_null());
    assert!(pack.to_markdown().contains("irreversible"));
}

#[test]
fn signoff_escapes_diagnostics_and_guards_every_float() {
    let m = compile("x\n\nprocedure main\n  x ^= 1\n");
    let mut pack = build_netlist_signoff(
        &m,
        1,
        &[],
        PhaseLoadBudget {
            max_imbalance_ratio: Some(f64::NAN),
            max_phase_fets: None,
        },
    );
    assert!(matches!(pack.verdict, SignoffVerdict::Fail(_)));
    let mut name: String = (0..=31).map(char::from).collect();
    name.push_str("λ\"\\|<>&");
    pack.name = name.clone();
    pack.verdict = SignoffVerdict::Fail(vec![name.clone()]);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let t = pack.timing.as_mut().unwrap();
        t.verilog.mean_fanout = bad;
        t.lal2.imbalance_ratio = Some(bad);
        t.optical.propagation_latency_s = bad;
        t.optical.tuning_energy_j = bad;
        let doc = json::parse(&pack.to_json());
        assert_eq!(doc.field("name").as_str(), name);
        assert_eq!(doc.field("reasons").as_arr()[0].as_str(), name);
        assert!(doc.field("budget").field("max_imbalance_ratio").is_null());
        let timing = doc.field("timing");
        assert!(timing.field("verilog").field("mean_fanout").is_null());
        assert!(timing.field("2LAL").field("imbalance_ratio").is_null());
        let optical = timing.field("optical").field("analytical");
        assert!(optical.field("propagation_latency_s").is_null());
        assert!(optical.field("tuning_energy_j").is_null());
        let md = pack.to_markdown();
        assert!(md.contains("&#124;&lt;&gt;&amp;"));
        assert!(md.contains("and unavailable for max / min."));
        assert!(md.contains("| unavailable |"));
        assert!(!md.contains("null"));
    }
}
