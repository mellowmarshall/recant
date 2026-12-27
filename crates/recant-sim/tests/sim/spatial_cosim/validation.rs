use super::*;
use recant_sim::spatial_cosim::report::canonical_report;

fn invalid(edit: impl FnOnce(&mut SpatialSimTopology)) {
    let mut t = stacked_3d_hybrid_4island();
    edit(&mut t);
    assert!(t.validate().is_err(), "{t:?}");
    assert!(solve(&t).is_err());
}

#[test]
fn topology_rejects_ambiguous_and_ungrounded_graphs() {
    invalid(|t| t.islands.clear());
    invalid(|t| t.islands[0].id = 20);
    invalid(|t| t.islands[0].name = t.islands[1].name.clone());
    invalid(|t| t.islands[0].name = " ".into());
    invalid(|t| t.links[0].id = 2);
    invalid(|t| t.links[0].name = t.links[1].name.clone());
    invalid(|t| t.links[0].name.clear());
    invalid(|t| t.links[2].src = 40);
    invalid(|t| t.links[0].src = 100);
    invalid(|t| t.links[0].dst = 100);
    invalid(|t| t.links[0].dst = 20);
    invalid(|t| t.links[0].crossings = 1);
    invalid(|t| t.links[2].cu_bumps = 1);
    invalid(|t| {
        t.links[0].tsvs = 0;
        t.links[0].cu_bumps = 0;
    });
    invalid(|t| t.islands[2].tier = 2);
    invalid(|t| t.islands[1].x_um = 0.0);
    invalid(|t| {
        t.links.clear();
        for node in &mut t.islands {
            node.tier += 1;
        }
    });
    invalid(|t| {
        t.links.clear();
        for node in &mut t.islands[2..] {
            node.y_um = 2000.0;
        }
    });
    invalid(|t| t.links[3].lanes = 65);
    invalid(|t| t.links[0].lanes = 0);
    invalid(|t| t.links[0].word_bits = 0);
    invalid(|t| t.config.max_iters = 0);
}

#[test]
fn invalid_numbers_and_transient_states_fail_closed() {
    for x in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        invalid(|t| t.islands[0].frequency_hz = x);
        invalid(|t| t.islands[0].area_mm2 = x);
        invalid(|t| t.islands[0].capacitance_f = x);
        invalid(|t| t.links[0].length_um = x);
        invalid(|t| t.links[0].words_per_sec = x);
        invalid(|t| t.config.lateral_k_per_w_mm = x);
        invalid(|t| t.config.sink_k_mm2_per_w = x);
        invalid(|t| t.config.oxide_k_mm2_per_w = x);
        invalid(|t| t.config.heat_capacity_j_per_k_mm2 = x);
        invalid(|t| t.config.doubling_k = x);
        invalid(|t| t.config.tol_k = x);
        invalid(|t| t.config.vdd_v = x);
        assert!(transient_step(&single(), &[25.0], x).is_err());
    }
    for x in [-273.15, f64::NAN, f64::INFINITY] {
        invalid(|t| t.config.ambient_c = x);
        invalid(|t| t.config.t_ref_c = x);
        invalid(|t| t.config.t_runaway_c = x);
        invalid(|t| t.islands[0].t_max_c = Some(x));
        invalid(|t| t.islands[0].leak_ref_w = x);
        invalid(|t| t.islands[0].fixed_w = x);
        invalid(|t| t.islands[0].activity = x);
        assert!(transient_step(&single(), &[x], 1.0).is_err());
    }
    assert!(transient_step(&single(), &[], 1.0).is_err());
    invalid(|t| t.islands[0].x_um = f64::NAN);
    invalid(|t| t.islands[0].y_um = f64::INFINITY);
    invalid(|t| t.islands[0].activity = 1.1);
    invalid(|t| t.links[0].words_per_sec = f64::MAX);
    invalid(|t| t.config.min_snr_db = f64::NAN);
    invalid(|t| t.config.min_q = f64::INFINITY);
    invalid(|t| t.config.max_skew_deg = f64::NAN);
    invalid(|t| t.config.conversion_j_per_bit = f64::NAN);
}

#[test]
fn deterministic_reports_label_failures_without_inventing_equilibria() {
    let report = canonical_report().unwrap();
    assert_eq!(report, canonical_report().unwrap());
    for text in [&report.json, &report.markdown] {
        for (name, _) in canonical() {
            assert_eq!(text.matches(name).count(), 1);
        }
        assert!(text.contains("[I] UNCALIBRATED"));
        assert!(text.contains("thermal_runaway_cutoff"));
        for s in ["NaN", "inf", "-0.0"] {
            assert!(!text.contains(s));
        }
    }
    assert_eq!(report.json.matches(r#""verdict":"pass""#).count(), 3);
    assert_eq!(report.json.matches(r#""point":null"#).count(), 1);
    assert_eq!(report.json.matches(r#""last_pass":"#).count(), 9);
    assert_eq!(report.json.matches(r#""first_fail":"#).count(), 9);
}
