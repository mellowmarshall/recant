#![doc = "Integration, numerical, and DEAD-008 anti-fraud tests for Track 2 ETG/ATG floorplanning and Convex QP clock equalization."]

use recant_layout::etg_floorplan::*;
use recant_layout::spatial_floorplan;
use recant_layout::spatial_links::SpatialLinkRules;

fn close(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "actual={actual} expected={expected} tol={tol}"
    );
}

#[test]
fn andrews_monotone_chain_hull_and_etg_capacity_are_exact() {
    let square = [
        Point2D::new(0.0, 0.0),
        Point2D::new(100.0, 0.0),
        Point2D::new(100.0, 100.0),
        Point2D::new(0.0, 100.0),
        Point2D::new(50.0, 50.0),
        Point2D::new(25.0, 75.0),
        Point2D::new(100.0, 0.0),
    ];
    let h = convex_hull(&square).unwrap();
    assert_eq!(h.len(), 4);
    close(hull_perimeter(&square).unwrap(), 400.0, 1e-9);
    close(etg_wire_capacity_bit_um(&square, 16).unwrap(), 3200.0, 1e-9);
    close(single_axis_span_bit_um(&square, 16).unwrap(), 1600.0, 1e-9);
    assert!(
        etg_wire_capacity_bit_um(&square, 16).unwrap()
            / single_axis_span_bit_um(&square, 16).unwrap()
            > 1.99
    );

    let collinear = [
        Point2D::new(0.0, 0.0),
        Point2D::new(30.0, 40.0),
        Point2D::new(60.0, 80.0),
    ];
    assert_eq!(convex_hull(&collinear).unwrap().len(), 2);
    close(hull_perimeter(&collinear).unwrap(), 200.0, 1e-9);
    close(
        etg_wire_capacity_bit_um(&collinear, 8).unwrap(),
        800.0,
        1e-9,
    );

    assert_eq!(
        convex_hull(&[Point2D::new(f64::NAN, 0.0)]),
        Err(EtgError::NonFinite)
    );
    assert_eq!(
        etg_wire_capacity_bit_um(&square, 0),
        Err(EtgError::Invalid("bit_width"))
    );
}

#[test]
fn escape_tradeoff_proves_copy_gates_cannot_beat_etg_while_3d_tsv_and_wdm_save_wire_capacity() {
    let rules = SpatialLinkRules::default();
    let ring = [
        Point2D::new(0.0, 0.0),
        Point2D::new(400.0, 0.0),
        Point2D::new(400.0, 400.0),
        Point2D::new(0.0, 400.0),
    ];
    let tr = analyze_escape_tradeoff("shared_weight_quad", &ring, 32, &rules).unwrap();
    close(tr.hull_perimeter_um, 1600.0, 1e-9);
    close(tr.etg_wire_capacity_bit_um, 25_600.0, 1e-9);
    close(tr.copy_gate_win_s10.planar_wire_savings_pct, 0.0, 1e-9);
    close(tr.copy_gate_win_s02.planar_wire_savings_pct, 0.0, 1e-9);
    assert!(tr.copy_gate_win_s10.energy_fj_per_word < tr.copy_gate_win_s02.energy_fj_per_word);
    assert!(tr.copy_gate_win_s10.delay_ps < tr.planar.delay_ps);
    assert!(tr.hybrid_3d_tsv.planar_wire_savings_pct > 20.0);
    assert!(tr.folded_3d_perimeter_um < tr.hull_perimeter_um);
    close(tr.photonic_wdm.planar_wire_savings_pct, 100.0, 1e-9);
    assert!(
        analyze_escape_tradeoff("too_small", &ring[..2], 16, &rules).is_err(),
        "k < 3 must fail closed"
    );
}

#[test]
fn atg_alpha_plus_beta_gate_enforces_wire_bound_and_fails_closed() {
    let q = QuantizationSpec {
        total_bits: 16,
        dropped_lsb_bits: 4.0,
    };
    let alpha = q.alpha().unwrap();
    close(alpha, 0.25, 1e-12);

    let rns = RnsModuli {
        full_moduli: vec![7, 11, 13, 17],
        retained_moduli: vec![7, 11, 13],
    };
    let beta = rns.beta().unwrap();
    assert!(beta > 0.20 && beta < 0.35);
    assert!(alpha + beta < 1.0);

    let bad_rns = RnsModuli {
        full_moduli: vec![6, 9, 11],
        retained_moduli: vec![6, 11],
    };
    assert_eq!(bad_rns.beta(), Err(EtgError::NonCoprimeModuli));

    let perimeter = 400.0;
    let bits = 16_u16;
    let etg = 0.5 * perimeter * f64::from(bits);
    let atg_bound = (1.0 - alpha - beta) * etg;

    let pass = evaluate_atg_gate(&AtgGateInput {
        net_id: "valid_rns_quant".into(),
        terminal_count: 4,
        hull_perimeter_um: perimeter,
        bit_width: bits,
        alpha,
        beta,
        provisioned_capacity_bit_um: atg_bound + 5.0,
    })
    .unwrap();
    assert_eq!(pass.verdict, AtgVerdict::Pass);
    assert!(pass.verdict.is_pass());
    assert!(pass.margin_bit_um > 0.0);

    let violation = evaluate_atg_gate(&AtgGateInput {
        net_id: "overcompressed_net".into(),
        terminal_count: 4,
        hull_perimeter_um: perimeter,
        bit_width: bits,
        alpha,
        beta,
        provisioned_capacity_bit_um: atg_bound * 0.75,
    })
    .unwrap();
    assert_eq!(violation.verdict, AtgVerdict::WireBoundViolation);
    assert!(!violation.verdict.is_pass());
    assert!(violation.required_extra_bits >= 1);

    let collapse = evaluate_atg_gate(&AtgGateInput {
        net_id: "collapsed_net".into(),
        terminal_count: 4,
        hull_perimeter_um: perimeter,
        bit_width: bits,
        alpha: 0.6,
        beta: 0.4,
        provisioned_capacity_bit_um: etg,
    })
    .unwrap();
    assert_eq!(collapse.verdict, AtgVerdict::InformationCollapse);
    assert!(!collapse.verdict.is_pass());

    assert!(
        evaluate_atg_gate(&AtgGateInput {
            net_id: "nan_input".into(),
            terminal_count: 4,
            hull_perimeter_um: f64::NAN,
            bit_width: bits,
            alpha: 0.2,
            beta: 0.2,
            provisioned_capacity_bit_um: 100.0,
        })
        .is_err()
    );
}

#[test]
fn strongly_poly_trim_qp_and_projections_achieve_machine_precision_kkt() {
    let w = project_simplex_4([0.8, -0.2, 0.6, 0.3]);
    close(w.iter().sum(), 1.0, 1e-12);
    assert!(w.iter().all(|&x| x >= -1e-12));

    let u_proj = project_bounded_budget_4([500.0, 400.0, 300.0, 200.0], 350.0, 900.0);
    close(u_proj.iter().sum(), 900.0, 1e-10);
    assert!(u_proj.iter().all(|&x| (0.0..=350.0 + 1e-10).contains(&x)));

    let base = [2800.0, 1200.0, 2600.0, 1400.0];
    let (u_opt, kkt_res) = solve_trim_qp_exact(base, 2500.0, 5000.0, 1e-4);
    assert!(kkt_res < 1e-9, "KKT residual too large: {kkt_res}");
    let tot = [
        base[0] + u_opt[0],
        base[1] + u_opt[1],
        base[2] + u_opt[2],
        base[3] + u_opt[3],
    ];
    let max_t = tot.iter().copied().fold(0.0_f64, f64::max);
    let min_t = tot.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(
        max_t - min_t < 1.0,
        "unconstrained trim QP must equalize phases: {tot:?}"
    );

    let (u_tight, kkt_tight) = solve_trim_qp_exact(base, 2500.0, 1200.0, 1e-4);
    assert!(kkt_tight < 1e-9, "budgeted KKT residual: {kkt_tight}");
    close(u_tight.iter().sum(), 1200.0, 1e-9);
}

#[test]
fn track2_suite_proves_etg_vs_mincut_and_qp_equalization_with_dead008_verification() {
    let suite = run_track2_suite().unwrap();
    assert_eq!(suite.len(), 6);

    let report = render_track2_report(&suite);
    assert!(report.json.contains("recant.layout.track2_etg_atg_qp.v1"));
    assert!(report.markdown.contains("systolic_8x8_r4lal"));
    assert!(report.markdown.contains("butterfly4_chain"));
    assert!(report.markdown.contains("adder4_chain"));
    println!("{}", report.markdown);

    let mut blindspot_total = 0_usize;
    for res in &suite {
        let fp = &res.floorplan;
        assert!(
            fp.k3_hyperedge_count >= 1,
            "{} must have k >= 3 nets",
            fp.name
        );
        assert!(
            fp.etg_optimized.total_cost <= fp.naive.total_cost + 1e-9,
            "{} ETG regressed vs naive",
            fp.name
        );
        assert!(
            fp.etg_optimized.total_cost <= fp.mincut_2way.total_cost + 1e-9,
            "{} ETG regressed vs mincut",
            fp.name
        );
        assert!(
            fp.etg_optimized.metrics.k3_etg_bit_um <= fp.naive.metrics.k3_etg_bit_um + 1e-6,
            "{} k>=3 ETG regressed vs naive",
            fp.name
        );
        assert!(
            fp.etg_optimized.metrics.k3_etg_bit_um <= fp.mincut_2way.metrics.k3_etg_bit_um + 1e-6,
            "{} k>=3 ETG regressed vs mincut",
            fp.name
        );
        blindspot_total += fp.mincut_blindspots.len();
        assert!(res.atg_summary.all_pass, "{} ATG summary failed", fp.name);

        let cq = &res.clock_qp;
        assert!(
            cq.qp_kkt_residual < 1e-8,
            "{} KKT residual {}",
            cq.name,
            cq.qp_kkt_residual
        );
        assert!(cq.dead008_audit.reextraction_exact);
        assert!(cq.dead008_audit.coordinate_coupled);
        assert!(cq.dead008_audit.coord_sensitivity_ff > 1e-6);
        assert!(cq.dead008_audit.budgets_satisfied);
        assert!(
            cq.qp_discrete_5bit.worst_detuning_ppm <= cq.naive.worst_detuning_ppm + 1e-6,
            "{} QP-5b worsened detuning",
            cq.name
        );
        assert!(
            cq.qp_discrete_win_s12_8bit.worst_detuning_ppm <= cq.naive.worst_detuning_ppm + 1e-6,
            "{} QP-8b WIN-S12 worsened detuning",
            cq.name
        );
    }
    assert!(
        blindspot_total >= 10,
        "expected substantial 2-way min-cut k>=3 blindspots across real suite, got {blindspot_total}"
    );

    let sys4 = suite
        .iter()
        .find(|r| r.floorplan.name == "systolic_4x4_r4lal")
        .unwrap();
    assert!(sys4.floorplan.k3_etg_reduction_vs_naive_pct > 15.0);
    assert!(sys4.floorplan.k3_etg_reduction_vs_mincut_pct > 15.0);
    assert!(
        sys4.clock_qp.qp_discrete_win_s12_8bit.worst_detuning_ppm
            < sys4.clock_qp.naive.worst_detuning_ppm * 0.05
    );
    assert!(
        sys4.clock_qp.qp_discrete_win_s12_8bit.worst_detuning_ppm
            < sys4.clock_qp.greedy_rotation.worst_detuning_ppm
    );

    let sys8 = suite
        .iter()
        .find(|r| r.floorplan.name == "systolic_8x8_r4lal")
        .unwrap();
    assert_eq!(sys8.floorplan.macro_count, 64);
    assert_eq!(sys8.clock_qp.island_count, 4);
    assert!(sys8.floorplan.k3_etg_reduction_vs_naive_pct > 12.0);
    assert!(sys8.floorplan.k3_etg_reduction_vs_mincut_pct > 15.0);
    assert!(
        sys8.clock_qp.qp_discrete_win_s12_8bit.worst_detuning_ppm
            < sys8.clock_qp.naive.worst_detuning_ppm * 0.05
    );
}

#[test]
fn dead008_catches_tampered_array_rotation_claims() {
    let spec = systolic_4x4_r4lal();
    let fp = run_floorplan_comparison(&spec).unwrap();
    let qp = solve_resonant_clock_qp(&spec, &fp.etg_optimized.origins).unwrap();
    let bank8 = MimTrimBank::win_s12_8bit();
    assert!(
        verify_dead008(
            &spec,
            &fp.etg_optimized.origins,
            &qp.qp_discrete_win_s12_8bit,
            bank8
        )
        .is_ok()
    );

    let mut fake = qp.qp_discrete_win_s12_8bit.clone();
    fake.islands[0].c_wire_ff = [0.0; 4];
    assert!(matches!(
        verify_dead008(&spec, &fp.etg_optimized.origins, &fake, bank8),
        Err(EtgError::Dead008Violation(_))
    ));

    let mut moved_only = fp.etg_optimized.origins.clone();
    moved_only.get_mut(&spec.macros[0].id).unwrap().x_um += 50.0;
    assert!(matches!(
        verify_dead008(&spec, &moved_only, &qp.qp_discrete_win_s12_8bit, bank8),
        Err(EtgError::Dead008Violation(_))
    ));

    let mut zero_wire_spec = spec.clone();
    zero_wire_spec.wire_cap_ff_per_um = 0.0;
    assert!(matches!(
        solve_resonant_clock_qp(&zero_wire_spec, &fp.etg_optimized.origins),
        Err(EtgError::Dead008Violation(_))
    ));

    let mut overlapping = fp.etg_optimized.origins.clone();
    let p0 = overlapping[&spec.macros[0].id];
    overlapping.insert(spec.macros[1].id.clone(), p0);
    assert_eq!(
        solve_resonant_clock_qp(&spec, &overlapping),
        Err(EtgError::Overlap)
    );
}

#[test]
fn long_reach_global_broadcast_crosses_over_to_photonic_wdm_escape() {
    let rules = SpatialLinkRules::default();
    let reticle_ring = [
        Point2D::new(0.0, 0.0),
        Point2D::new(4_000.0, 0.0),
        Point2D::new(4_000.0, 4_000.0),
        Point2D::new(0.0, 4_000.0),
    ];
    let tr = analyze_escape_tradeoff("global_reticle_bcast", &reticle_ring, 64, &rules).unwrap();
    assert_eq!(tr.recommended, EscapeMode::PhotonicWdmEscape);
    assert!(tr.photonic_wdm.delay_ps < tr.planar.delay_ps);
    assert!(tr.photonic_wdm.energy_fj_per_word < tr.planar.energy_fj_per_word);
}

#[test]
fn track2_suite_report_is_deterministic_json_and_markdown() {
    let a = render_track2_report(&run_track2_suite().unwrap());
    let b = render_track2_report(&run_track2_suite().unwrap());
    assert_eq!(a, b);
    assert!(a.json.starts_with('{') && a.json.ends_with('}'));
    println!("{}", a.json);
}

#[test]
fn integrates_with_edition_2028_spatial_floorplan_suite_and_replays_bit_exact() {
    let mut ed2028 = spatial_floorplan::canonical_suite();
    let mesh = ed2028.remove("mesh_3x3").unwrap();
    let lifted = from_spatial_floorplan_spec("ed2028_mesh_3x3", &mesh);
    let r1 = run_track2_benchmark(&lifted).unwrap();
    let r2 = run_track2_benchmark(&lifted).unwrap();
    assert_eq!(r1, r2);
    assert!(r1.floorplan.k3_hyperedge_count >= 1);
    assert!(r1.clock_qp.dead008_audit.coordinate_coupled);
}
