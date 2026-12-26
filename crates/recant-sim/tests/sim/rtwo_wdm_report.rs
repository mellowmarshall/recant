//! Report order, cross-format consistency and free-text escaping.

use recant_sim::rtwo_wdm_report::{PROVENANCE, rtwo_wdm_report};

#[test]
fn deterministic_sweeps_and_matching_report_rows() {
    let report = rtwo_wdm_report("Ring and comb").unwrap();
    let repeated = rtwo_wdm_report("Ring and comb").unwrap();
    let json = report.to_json();
    let md = report.to_markdown();
    assert_eq!(report, repeated);
    assert_eq!(json, repeated.to_json());
    assert_eq!(md, repeated.to_markdown());
    assert!(json.contains(PROVENANCE) && md.contains(PROVENANCE));
    assert_eq!(json.matches("\"f_osc_hz\":").count(), 6);
    assert_eq!(json.matches("\"tap\":").count(), 48);
    assert_eq!(json.matches("\"ber\":").count(), 48);
    assert_eq!(json.matches("\"e_total_j_per_bit\":").count(), 48);
    let rows: Vec<_> = md
        .lines()
        .filter(|line| line.starts_with("| ") && line.as_bytes()[2].is_ascii_digit())
        .collect();
    assert_eq!(rows.len(), 6 + 3 * 48);
    for (index, p) in report.rtwo.iter().enumerate() {
        assert_eq!(p.imbalance, [0.0, 0.02, 0.07, 0.15, 0.35, 0.55][index]);
        assert!(json.contains(&format!("\"eta_rtwo\":{:?}", p.metrics.eta_rtwo)));
        assert!(json.contains(&format!("\"q_ohmic\":{:?}", p.metrics.q_ohmic.unwrap())));
        assert!(json.contains(&format!("\"eta_ohmic\":{:?}", p.metrics.eta_ohmic)));
        assert!(json.contains(&format!(
            "\"bragg_attenuation_half\":{:?}",
            p.metrics.bragg_attenuation_half
        )));
        assert!(rows[index].ends_with(&format!(" {:.6} |", p.metrics.eta_rtwo)));
    }
    for (i, point) in report.wdm.iter().enumerate() {
        let c = point.config;
        assert_eq!(c.num_channels, [4, 8, 16, 32][i / 12]);
        assert_eq!(c.length_mm, [1.0, 5.0, 10.0, 20.0][i / 3 % 4]);
        assert_eq!(c.delta_t_k, [0.0, 30.0, 60.0][i % 3]);
        let m = &point.metrics;
        let margin = m.receiver.link_margin_db;
        let energy = m.energy.e_total_j_per_bit;
        assert!(json.contains(&format!("\"link_margin_db\":{margin:?}")));
        assert!(rows[54 + i].ends_with(&format!(" {margin:.6} |")));
        assert!(json.contains(&format!("\"e_total_j_per_bit\":{energy:?}")));
        assert!(rows[102 + i].contains(&format!(" {energy:.6e} |")));
        assert_eq!(margin >= 0.0, m.receiver.ber <= c.target_ber);
    }
}

#[test]
fn escape_untrusted_titles_and_handle_edited_nonfinite_fields() {
    let mut report = rtwo_wdm_report("Ω\"\\\0\r\n\x1f\u{7f}\u{2028}|\x60<>&").unwrap();
    report.rtwo[0].metrics.f_osc_hz = f64::NAN;
    report.rtwo[1].metrics.taps[1].magnitude = f64::NEG_INFINITY;
    report.wdm[2].metrics.energy.crossover_length_mm = Some(f64::INFINITY);
    let json = report.to_json();
    assert!(json.contains(r#"Ω\"\\\u0000\u000d\u000a\u001f"#));
    assert!(json.contains("\"f_osc_hz\":null"));
    assert!(json.contains("\"magnitude\":null"));
    assert!(json.contains("\"crossover_length_mm\":null"));
    let md = report.to_markdown();
    let title = md.lines().next().unwrap();
    assert!(title.ends_with("&#124;&#96;&#60;&#62;&#38;"));
    assert!(!title.chars().any(char::is_control));
    assert!(!title.contains(['|', '\x60', '<', '>', '\u{2028}']));
    assert!(md.contains(" — |"));
    for text in [&md, &json] {
        assert!(!text.contains("NaN") && !text.contains("inf") && !text.contains("Infinity"));
    }
}
