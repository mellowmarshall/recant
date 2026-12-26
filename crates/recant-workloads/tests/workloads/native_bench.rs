use recant_workloads::native_bench::{Measurement, Report, Timing, run};

#[test]
fn real_native_kernels_pass_both_directions() {
    assert_eq!(run(0).unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
    let report = run(1024).expect("workspace compiler and host C99 driver");
    assert_eq!(report.arch, std::env::consts::ARCH);
    assert!(!report.compiler.is_empty());
    assert_eq!(report.measurements.len(), 6);
    let json = report.to_json();
    let md = report.to_markdown();
    for m in &report.measurements {
        assert!(json.contains(m.kernel) && md.contains(m.kernel));
        for t in [m.forward, m.backward] {
            assert!(t.recant_ns_per_op > 0.0 && t.reference_ns_per_op > 0.0);
            assert_eq!(
                t.slowdown_ratio(),
                t.recant_ns_per_op / t.reference_ns_per_op
            );
            assert!(t.slowdown_ratio().is_finite());
        }
    }
    assert!(json.contains("measured_host_wall_clock_o3"));
    assert_eq!(json, report.to_json());
    assert_eq!(md, report.to_markdown());
}

fn sample() -> Report {
    Report {
        compiler: "cc | `x` \"y\" \\ \r\n\u{1f}".into(),
        arch: "test",
        iterations: 1,
        measurements: vec![Measurement {
            kernel: "a|`b\rc\nd",
            forward: Timing {
                recant_ns_per_op: 1.0,
                reference_ns_per_op: 0.0,
            },
            backward: Timing {
                recant_ns_per_op: f64::NAN,
                reference_ns_per_op: f64::INFINITY,
            },
        }],
    }
}

#[test]
fn json_escapes_controls_and_guards_non_finite_ratios() {
    let s = sample().to_json();
    assert!(s.contains(r#"\"y\" \\ \u000d\u000a\u001f"#), "{s}");
    assert_eq!(s.matches(r#""slowdown_ratio":null"#).count(), 2);
    assert_eq!(s.matches(":null").count(), 4);
    assert!(!s.chars().any(char::is_control));
    assert!(!s.contains("NaN") && !s.contains("inf"));
}

#[test]
fn markdown_cells_cannot_add_columns_or_lines() {
    let s = sample().to_markdown();
    assert!(s.contains("cc &#124; &#96;x&#96;"));
    assert!(!s.contains('\r'));
    let row = s.lines().last().unwrap();
    assert!(row.starts_with("| a&#124;&#96;b c d |"), "{row}");
    assert_eq!(row.matches('|').count(), 8);
}
