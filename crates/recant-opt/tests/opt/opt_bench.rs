//! Every benchmark entry must be independently verifiable.

#[path = "../../examples/opt_bench/cases.rs"]
mod cases;

use crate::pebble_fixtures::lowered;
use recant_mir::interp::Stop;
use recant_mir::law_audit::LawAuditConfig;
use recant_opt::opt_bench_report::{BenchTarget, OptBenchCase, run_opt_bench_suite};

fn small() -> OptBenchCase {
    let mut audit = LawAuditConfig::new(vec![vec![3, 5], vec![7, 5]], 64);
    audit.secret_vars.insert(0);
    OptBenchCase {
        name: "pair".into(),
        module: lowered("x y procedure main x ^= y; y ^= x; x ^= y"),
        audit,
        traps: vec![],
    }
}

#[test]
fn real_workloads_pass_every_profile_and_restore_all_witnesses() {
    let cases = cases::suite();
    let report = run_opt_bench_suite(&cases).unwrap();
    assert_eq!(report.rows.len(), 32);
    for (case, rows) in cases.iter().zip(report.rows.as_chunks::<4>().0) {
        for (row, target) in rows.iter().zip(BenchTarget::ALL) {
            assert_eq!(row.target, target);
            assert_eq!(row.workload, case.name);
            assert_eq!(row.restored, case.audit.inputs.len());
            assert_eq!(row.trace_pairs, row.restored / 2);
            assert!(row.after.cost <= row.before.cost);
            assert_eq!(row.trap_pairs, case.traps.len());
            match row.workload.as_str() {
                "photonic_swap" => {
                    assert_eq!((row.before.instructions, row.after.instructions), (3, 1));
                    assert_eq!((row.before.swaps, row.after.swaps), (0, 1));
                }
                "leaf_inverse" => {
                    assert_eq!((row.before.instructions, row.after.instructions), (5, 3));
                    assert_eq!(row.rewrites, 5);
                }
                "division_guard" => {
                    assert_eq!(row.before, row.after);
                    assert_eq!(row.trap_pairs, 1);
                }
                "park_guard" => {
                    assert_eq!((row.before.instructions, row.after.instructions), (8, 4));
                    assert_eq!(row.trap_pairs, 1);
                }
                "arx_feistel" | "fir" | "fft8_q15" | "simd_fixed_law" => {
                    assert!(row.after.instructions < row.before.instructions);
                }
                other => panic!("unexpected workload {other}"),
            }
        }
    }
}

#[test]
fn deterministic_profile_prices_match_passive_and_ramp_models() {
    let cases = [small()];
    let a = run_opt_bench_suite(&cases).unwrap();
    let b = run_opt_bench_suite(&cases).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.to_json(), b.to_json());
    assert_eq!(a.to_markdown(), b.to_markdown());
    let prices: Vec<_> = a
        .rows
        .iter()
        .map(|r| (r.target.name(), r.before.cost, r.after.cost))
        .collect();
    assert_eq!(
        prices,
        [
            ("pisa-t", 4, 2),
            ("adiabatic-2lal", 55, 35),
            ("rtwo-8-phase", 105, 65),
            ("optical-mzi", 107, 37),
        ]
    );
}

#[test]
fn strict_json_and_sanitized_markdown_keep_one_row_per_label() {
    let mut case = small();
    case.name = (0u8..32).map(char::from).collect();
    case.name.push_str("\x7fλ\"\\|`&<>[link]*~");
    let report = run_opt_bench_suite(&[case]).unwrap();
    let json = report.to_json();
    assert!(!json.chars().any(|c| c < ' '));
    assert!(json.contains(r#"\u0000\u0001"#));
    assert!(json.contains(r#"\u001f"#));
    assert!(json.contains(r#"λ\"\\|`\u0026\u003c\u003e"#));
    assert_eq!(json.matches("\"trace_pairs\":1").count(), 4);
    assert!(!json.contains("NaN") && !json.contains("Infinity"));
    let md = report.to_markdown();
    assert_eq!(md.lines().filter(|l| l.starts_with('|')).count(), 6);
    for row in md.lines().skip(2).take(4) {
        assert_eq!(row.matches('|').count(), 10);
        assert!(!row.contains(['`', '<', '>']));
        assert!(!row.chars().any(char::is_control));
        for code in (0..32).chain([127]) {
            assert!(row.contains(&format!("\\u{code:04x}")));
        }
        assert!(row.contains("&#124;&#96;&#38;&#60;&#62;&#91;link&#93;&#42;&#126;"));
    }
}

#[test]
fn missing_l8_evidence_or_incorrect_stops_abort_the_report() {
    let mut case = small();
    case.audit.secret_vars.clear();
    assert!(run_opt_bench_suite(&[case]).unwrap_err().contains("L8"));
    let mut case = small();
    case.module = lowered("x y procedure main if x then y += 1 else y -= 1 fi x");
    assert!(run_opt_bench_suite(&[case]).unwrap_err().contains("L8"));
    let mut case = small();
    case.traps.push((vec![0, 0], Stop::Assert));
    assert!(run_opt_bench_suite(&[case]).unwrap_err().contains("trap 0"));
    let mut case = small();
    case.audit.step_limit = 1;
    assert!(run_opt_bench_suite(&[case]).unwrap_err().contains("SFuel"));
}
