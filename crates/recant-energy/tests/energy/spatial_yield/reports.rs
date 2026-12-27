use super::*;

#[test]
fn byte_exact_replay_and_provenance() {
    let input = plan(64);
    let reports = spatial_yield_suite(input).unwrap();
    let replay = spatial_yield_suite(input).unwrap();
    let json = render_json(&reports).unwrap();
    let md = render_markdown(&reports).unwrap();
    assert_eq!(json.as_bytes(), render_json(&replay).unwrap().as_bytes());
    assert_eq!(md.as_bytes(), render_markdown(&replay).unwrap().as_bytes());
    assert!(json.contains(r#""calibrated":false,"provenance_tag":"[I] UNCALIBRATED""#));
    assert!(md.starts_with("# Spatial fabric yield — [I] UNCALIBRATED"));
    assert!(md.contains("Provenance legend"));
    assert_eq!(md.matches("— [I] UNCALIBRATED\n\n|").count(), 15);
    for k in STRATEGIES {
        assert_eq!(json.matches(&format!(r#""fabric":"{k}""#)).count(), 5);
    }
    for (key, n) in [
        ("energy_pj", 25),
        ("edp_js", 25),
        ("s_i", 300),
        ("s_ti", 300),
        ("margin_10_pct", 50),
        ("margin_25_pct", 50),
        ("worst_vertex", 50),
        ("worst_sample", 50),
    ] {
        assert_eq!(json.matches(&format!("\"{key}\":")).count(), n, "{key}");
    }
    assert!(!json.contains("null"));
}

#[test]
fn labels_are_values_and_negative_zero_is_canonical() {
    let mut r = analyze_yield(fir(), plan(16)).unwrap();
    r.workload.name = "x|<>&\n\t\\\"\0\u{2028}".into();
    r.workload.islands[0].stage = r.workload.name.clone();
    r.fabrics[1].energy_indices[2].s_i = -0.0;
    r.config.space.lo.optical_loss_db = -0.0;
    let json = render_json(std::slice::from_ref(&r)).unwrap();
    let md = render_markdown(std::slice::from_ref(&r)).unwrap();
    assert_eq!(
        json.matches(r#""x|<>&\u000a\u0009\\\"\u0000\u2028""#)
            .count(),
        2
    );
    assert_eq!(
        md.matches(r#"x&#124;&#60;&#62;&#38;\u000a\u0009&#92;"\u0000\u2028"#)
            .count(),
        2
    );
    assert!(json.contains(r#""optical_loss_db":0.0"#));
    r.fabrics[1].energy_indices[2].s_i = 0.0;
    r.config.space.lo.optical_loss_db = 0.0;
    assert_eq!(json, render_json(std::slice::from_ref(&r)).unwrap());
    assert_eq!(md, render_markdown(&[r]).unwrap());
}

#[test]
fn reject_inconsistent_quantiles_and_percentages() {
    let original = analyze_yield(fir(), plan(16)).unwrap();
    for i in 0..8 {
        let mut r = original.clone();
        let o = &mut r.fabrics[0].energy_pj;
        match i {
            0 => o.p05 = o.p95,
            1 => o.p95 = o.p05,
            2 => o.win_pct = -1.0,
            3 => o.win_pct = 101.0,
            4 => o.margin_10_pct = -1.0,
            5 => o.margin_10_pct = 101.0,
            6 => o.margin_25_pct = -1.0,
            _ => o.margin_25_pct = 101.0,
        }
        assert!(render_json(std::slice::from_ref(&r)).is_err(), "{i}");
        assert!(render_markdown(&[r]).is_err(), "{i}");
    }
}

#[test]
fn reject_nonfinite_edited_reports() {
    let original = analyze_yield(fir(), plan(16)).unwrap();
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for i in 0..10 {
            let mut r = original.clone();
            match i {
                0 => r.fabrics[0].energy_pj.mean = x,
                1 => r.fabrics[1].edp_js.worst_sample.corner.vdd_scale = x,
                2 => r.fabrics[2].energy_indices[1].s_i = x,
                3 => r.fabrics[3].link_share_indices[5].s_ti = x,
                4 => r.fabrics[4].mean_link_share = x,
                5 => r.fabrics[4].edp_js.worst_vertex.value = x,
                6 => r.config.space.hi.eta_clock = x,
                7 => r.config.prices.wall_plug = x,
                8 => r.workload.islands[0].steps = x,
                _ => r.workload.channels[0].length_mm = x,
            }
            assert!(render_json(std::slice::from_ref(&r)).is_err());
            assert!(render_markdown(&[r]).is_err());
        }
    }
}
