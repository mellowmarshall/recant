//! Deterministic signoff views and escaping at the public report boundary.

use recant_sim::co_sim_3d_report::{PROVENANCE, co_sim_3d_report};

#[test]
fn signoff_fields_round_trip_in_fixed_order() {
    let a = co_sim_3d_report("Eight phases").unwrap();
    let b = co_sim_3d_report("Eight phases").unwrap();
    let json = a.to_json();
    let md = a.to_markdown();
    assert_eq!(json, b.to_json());
    assert_eq!(md, b.to_markdown());
    assert!(md.contains("from tap one to tap zero"));
    assert!(json.contains(PROVENANCE) && md.contains(PROVENANCE));
    assert_eq!(json.matches("\"junction_k\":").count(), 36);
    assert_eq!(json.matches("\"q_ohmic\":").count(), 36);
    assert_eq!(md.matches("\n| ").count(), 74);
    for p in &a.points {
        assert!(json.contains(&format!("\"junction_k\":{:?}", p.junction_k)));
        assert!(json.contains(&format!("\"loop_gain\":{:?}", p.loop_gain)));
        assert!(json.contains(&format!("\"residual_k\":{:?}", p.residual_k)));
        assert!(json.contains(&format!("\"eta_eff\":{:?}", p.eta_eff)));
        assert!(md.contains(&format!(" {:.6} |", p.junction_k)));
    }
}

#[test]
fn signoff_escapes_titles_and_nonfinite_numbers() {
    let mut report = co_sim_3d_report("Ω\"\\\0\r\n\x1f\u{7f}\u{2028}\u{2029}|\x60<>&").unwrap();
    report.points[0].junction_k = f64::NAN;
    report.points[1].ring.q_ohmic = Some(f64::INFINITY);
    report.points[2].residual_k = f64::NEG_INFINITY;
    let json = report.to_json();
    assert!(json.contains(r#"Ω\"\\\u0000\u000d\u000a\u001f"#));
    for field in ["junction_k", "q_ohmic", "residual_k"] {
        assert!(json.contains(&format!("\"{field}\":null")));
    }
    assert!(!json.contains("NaN") && !json.contains("inf") && !json.contains("Infinity"));
    let md = report.to_markdown();
    let title = md.lines().next().unwrap();
    assert!(title.ends_with("&#124;&#96;&#60;&#62;&#38;"));
    assert!(!title.chars().any(char::is_control));
    assert!(!title.contains(['|', '\x60', '<', '>', '\u{2028}', '\u{2029}']));
    assert!(md.contains(" — |"));
}

#[test]
fn markdown_normalizes_negative_zero_only() {
    let mut report = co_sim_3d_report("Zero").unwrap();
    let baseline = report.to_markdown();
    report.points[0].config.rtwo_imbalance = -0.0;
    assert_eq!(report.to_markdown(), baseline);
    report.points[0].config.rtwo_imbalance = -1.0;
    assert!(report.to_markdown().contains("| 1 | -1 |"));
}
