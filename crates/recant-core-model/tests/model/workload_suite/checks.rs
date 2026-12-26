//! Independent tank traces, boundaries, and report encoding.

use crate::support::{core, timing};
use crate::trace::json::{self, Value};
use recant_core_model::events::Bits;
use recant_core_model::tank::analyze_snaps;
use recant_core_model::workload_suite::{
    ETAS, PipelineMode, SuiteReport, Workload, run_workload_suite,
};
use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, Machine, PEAK};

fn machine() -> Machine {
    let mut m = assemble(
        ".mem 2\n.data 0, 17, 29\nADDI r1, 3\nADDI r2, 7\nADD r1, r2\nEXCH r1, [r4]\nPARK r2\nHALT",
    )
    .unwrap()
    .machine;
    m.input.extend([23, 71]);
    m.output.push(345);
    m
}

fn run(ms: &[Machine], etas: &[f64], baseline: Option<f64>) -> Result<SuiteReport, String> {
    let w = Workload {
        name: "worker",
        machines: ms,
        baseline_a_j: baseline,
        baseline_basis: "",
    };
    run_workload_suite(&[w], 100, etas)
}

#[test]
fn observed_bundle_denominator_and_tank_match_both_legs() {
    for n in [1, 5] {
        let ms = vec![machine(); n];
        let report = run(&ms, &[0.85, 1.0], None).unwrap();
        let w = &report.workloads[0];
        for f in &w.final_machines {
            assert_eq!(f.park[2], PEAK);
            assert_eq!(f.mem, [10, 29]);
            assert_eq!(f.input, ms[0].input);
            assert_eq!(f.output, ms[0].output);
        }
        for (mode, row) in PipelineMode::ALL.into_iter().zip(&w.modes) {
            let mut model = core(timing(), ms.clone(), mode.dual());
            let bits = Bits::of(&timing(), 32, &[], 0);
            let bits = crate::support::bits(&timing(), bits, 32, mode.dual());
            for leg in [&row.forward, &row.backward] {
                let mut snaps = Vec::new();
                model
                    .run_observed(100, |_, _| {}, |s| snaps.push(s.clone()))
                    .unwrap();
                let slots = snaps.iter().filter(|s| s.wb_ops > 0).count();
                let pairs = snaps.iter().filter(|s| s.wb_ops == 2).count();
                assert_eq!(leg.active_issue_cycles, slots as u64);
                assert_eq!(leg.bundle_pct, 100.0 * pairs as f64 / slots as f64);
                for point in &leg.energy {
                    for end in &point.ends {
                        let hold = bits.core() - end.parked.stops * bits.context;
                        assert_eq!(end.tank, analyze_snaps(&snaps, hold).unwrap().summary());
                        if n == 5 {
                            assert_eq!(end.parked.cycles, 0);
                        }
                    }
                    assert_eq!(point.measured.ratio_vs_baseline_a, None);
                    assert_eq!(point.restated.advantage_vs_baseline_a, None);
                }
                for i in 0..n {
                    model.set_dir(i, Dir::Backward).unwrap();
                }
            }
        }
    }
}

#[test]
fn bad_inputs_and_irreversible_or_incomplete_runs_fail_closed() {
    let m = machine();
    let ms = std::slice::from_ref(&m);
    for x in [0.0, -0.0, -0.25, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert!(run(ms, &[0.9, x], None).unwrap_err().contains("eta"));
        assert!(
            run(ms, &ETAS, Some(x))
                .unwrap_err()
                .contains("baseline_a_j")
        );
    }
    assert!(run(ms, &[1.0001], None).is_err());
    assert!(run(ms, &[], None).is_err());
    assert!(run(ms, &ETAS, Some(f64::MAX)).is_err());
    assert!(run(&[], &ETAS, None).is_err());
    assert!(run(&vec![m.clone(); 6], &ETAS, None).is_err());
    for field in 0..4 {
        let mut bad = m.clone();
        match field {
            0 => bad.regs.truncate(31),
            1 => bad.park.truncate(31),
            2 => bad.dir = Dir::Backward,
            _ => bad.prog.truncate(0),
        }
        assert!(run(&[m.clone(), bad], &ETAS, None).is_err());
    }
    for src in ["HALT", "ADDI r1, 1\nBURN r1\nHALT", "ADDI r0, 1\nHALT"] {
        let bad = assemble(src).unwrap().machine;
        assert!(run(&[bad], &ETAS, None).is_err());
    }
    let mut partial = m.clone();
    partial.pc = 1;
    assert!(run(&[partial], &ETAS, None).is_err());
    let w = Workload {
        name: "short",
        machines: ms,
        baseline_a_j: None,
        baseline_basis: "",
    };
    for limit in [0, 1, 5] {
        assert!(run_workload_suite(std::slice::from_ref(&w), limit, &ETAS).is_err());
    }
}

#[test]
fn report_escapes_every_control_and_table_delimiter() {
    let mut label: String = ('\0'..='\x1f').collect();
    label.push_str("\x7f|");
    label.push_str("\u{60}&<>\"\\λ\u{2028}");
    let ms = [machine()];
    let w = Workload {
        name: &label,
        machines: &ms,
        baseline_a_j: None,
        baseline_basis: &label,
    };
    let mut report = run_workload_suite(&[w], 100, &[0.95]).unwrap();
    let md = report.to_markdown();
    assert_eq!(md, report.to_markdown());
    let escaped = r"\u0000";
    assert_eq!(md.matches(escaped).count(), 2);
    assert_eq!(md.matches(r"\u007f&#124;&#96;&#38;&#60;&#62;").count(), 2);
    assert!(!md.chars().any(|c| c != '\n' && c.is_control()));
    assert!(!md.contains(['<', '>', '\u{60}']));
    for s in md.lines().filter(|s| s.starts_with('|')) {
        assert!(matches!(s.matches('|').count(), 9 | 14));
    }
    let p = &mut report.workloads[0].modes[0].forward.energy[0];
    p.eta = f64::NAN;
    p.measured.core_j.0 = f64::INFINITY;
    p.ends[0].tank.peak_f = f64::NEG_INFINITY;
    let text = report.to_json();
    assert!(!text.contains("NaN") && !text.contains("inf"));
    assert!(text.contains(r#""eta":null"#));
    assert!(text.contains(r#""ratio_vs_baseline_a":null"#));
    let Value::Obj(root) = json::parse(&text).unwrap() else {
        panic!()
    };
    let Value::Arr(rows) = &root["workloads"] else {
        panic!()
    };
    let Value::Obj(row) = &rows[0] else { panic!() };
    assert_eq!(row["name"], Value::Str(label.clone()));
    assert_eq!(row["baseline_basis"], Value::Str(label));
}
