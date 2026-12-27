use super::*;

#[test]
fn canonical_cases_have_legal_cuts_and_replayable_depths() {
    let report = suite::run_suite().unwrap();
    let expected = [
        ("fft8_q15", &[1, 3, 5][..]),
        ("fir", &[]),
        ("arx_feistel", &[0, 1, 2, 3]),
        ("linear_arx", &[2]),
        ("baby_jev_tcn", &[1, 3, 5]),
        ("rev_transformer", &[0, 2, 4, 6]),
    ];
    assert_eq!(report.rows.len(), expected.len() * 2);
    for (pair, (name, restricted)) in report.rows.as_chunks::<2>().0.iter().zip(expected) {
        let (a, b) = (&pair[0].partition, &pair[1].partition);
        assert!(a.energy_pj <= b.energy_pj);
        assert!(a.energy_pj * a.latency_ps >= b.energy_pj * b.latency_ps);
        for (row, objective) in pair.iter().zip([MinEnergy, MinEdp]) {
            assert_eq!(row.workload, name);
            assert_eq!(row.objective, objective);
            let p = &row.partition;
            for &id in restricted {
                assert_ne!(p.domains[id], Optical);
            }
            for (i, c) in row.channels.iter().enumerate() {
                let cut = p.cuts.iter().find(|cut| cut.edge == i);
                let (src, dst) = (p.domains[c.src_stage], p.domains[c.dst_stage]);
                assert_eq!(cut.is_some(), src != dst);
                if let Some(cut) = cut {
                    assert_eq!(cut.eoe, src == Optical || dst == Optical);
                    assert_eq!(cut.link == OpticalWdm, cut.eoe);
                }
            }
            assert_eq!(fifo::verify(&row.actors, &row.channels), row.buffers);
        }
    }
}

#[test]
fn deterministic_reports_disclose_model_and_escape_all_user_labels() {
    let mut report = suite::run_suite().unwrap();
    let again = suite::run_suite().unwrap();
    assert_eq!(report.to_json(), again.to_json());
    assert_eq!(report.to_markdown(), again.to_markdown());
    let label = "λ\u{0000}\u{001f}\n\r\t\u{2028}\u{2029}|`<&>\\\"[x]*~";
    report.rows[0].workload = label.into();
    report.rows[0].names[1] = label.into();
    let json = report.to_json();
    let md = report.to_markdown();
    for output in [&json, &md] {
        assert!(output.contains("[I] UNCALIBRATED"));
        assert!(!output.contains("-0.0"));
    }
    assert!(!json.chars().any(|c| c < ' '));
    assert_eq!(json.matches(r#"λ\u0000\u001f\n\r\t"#).count(), 2);
    assert_eq!(json.matches(r#"\u003c\u0026\u003e\\\""#).count(), 2);
    assert_eq!(json.matches("\"n_min_live\":").count(), 12);
    assert_eq!(json.matches("\"n_zero_stall\":").count(), 12);
    assert_eq!(md.lines().count(), 16);
    assert_eq!(md.matches("&#124;&#96;&#60;&#38;&#62;&#92;").count(), 2);
    assert_eq!(md.matches(r"\u2028\u2029").count(), 2);
    for row in md.lines().skip(2) {
        assert_eq!(row.matches('|').count(), 11);
        assert!(!row.contains(['<', '>', '`']));
        assert!(!row.chars().any(char::is_control));
    }
}

#[test]
fn report_wire_format_normalizes_negative_zero_and_rejects_nonfinite_numbers() {
    let mut report = suite::run_suite().unwrap();
    let row = &mut report.rows[1];
    row.partition.energy_pj = -0.0;
    row.partition.latency_ps = f64::INFINITY;
    row.partition.cuts[0].link_pj = f64::NAN;
    row.partition.cuts[0].eoe_pj = f64::NEG_INFINITY;
    let json = report.to_json();
    assert!(json.contains(r#""energy_pj":0,"latency_ps":null,"edp_pj_ps":null"#));
    assert!(json.contains(r#""link_pj":null,"eoe":true,"eoe_pj":null"#));
    for output in [json, report.to_markdown()] {
        assert!(!output.contains("-0"));
        assert!(!output.contains("NaN"));
        assert!(!output.contains("inf"));
    }
}
