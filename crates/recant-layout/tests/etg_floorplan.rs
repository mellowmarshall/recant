#![doc = "Integration, numerical, 2LAL Chain::check, and adversarial DEAD-008/ATG/INL/physics regression tests for Track 2."]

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
    assert_eq!(convex_hull(&square).unwrap().len(), 4);
    close(hull_perimeter(&square).unwrap(), 400.0, 1e-9);
    close(etg_wire_capacity_bit_um(&square, 16).unwrap(), 3200.0, 1e-9);
    close(single_axis_span_bit_um(&square, 16).unwrap(), 1600.0, 1e-9);
    let collinear = [
        Point2D::new(0.0, 0.0),
        Point2D::new(30.0, 40.0),
        Point2D::new(60.0, 80.0),
    ];
    assert_eq!(convex_hull(&collinear).unwrap().len(), 2);
    close(hull_perimeter(&collinear).unwrap(), 200.0, 1e-9);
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
fn equal_sink_escape_tradeoffs_and_long_reach_photonic_crossover() {
    let ctx = EscapeContext::from_rules(SpatialLinkRules::default());
    let ring = [
        Point2D::new(0.0, 0.0),
        Point2D::new(400.0, 0.0),
        Point2D::new(400.0, 400.0),
        Point2D::new(0.0, 400.0),
    ];
    let tr = analyze_escape_tradeoff("shared_weight_quad", &ring, 32, &ctx).unwrap();
    close(tr.copy_gate_win_s10.geometric_planar_savings_pct, 0.0, 1e-9);
    close(tr.copy_gate_win_s02.geometric_planar_savings_pct, 0.0, 1e-9);
    assert!(tr.copy_gate_win_s10.energy_fj_per_word < tr.copy_gate_win_s02.energy_fj_per_word);
    assert!(tr.hybrid_3d_tsv.geometric_planar_savings_pct > 20.0);
    close(tr.photonic_wdm.geometric_planar_savings_pct, 100.0, 1e-9);
    assert!(analyze_escape_tradeoff("small", &ring[..2], 16, &ctx).is_err());

    let reticle = [
        Point2D::new(0.0, 0.0),
        Point2D::new(4_000.0, 0.0),
        Point2D::new(4_000.0, 4_000.0),
        Point2D::new(0.0, 4_000.0),
    ];
    let g = analyze_escape_tradeoff("reticle_bcast", &reticle, 64, &ctx).unwrap();
    assert_eq!(g.recommended, EscapeMode::PhotonicWdmEscape);
    assert!(g.photonic_wdm.energy_fj_per_word < g.planar.energy_fj_per_word);
}

#[test]
fn atg_gate_enforces_exact_boundaries_and_independent_channel_overflow() {
    let alpha = QuantizationSpec {
        total_bits: 16,
        dropped_lsb_bits: 4.0,
    }
    .alpha()
    .unwrap();
    let beta = RnsModuli {
        full_moduli: vec![7, 11, 13, 17],
        retained_moduli: vec![7, 11, 13],
    }
    .beta()
    .unwrap();
    assert_eq!(
        RnsModuli {
            full_moduli: vec![6, 9, 11],
            retained_moduli: vec![6, 11],
        }
        .beta(),
        Err(EtgError::NonCoprimeModuli)
    );

    let etg = 0.5 * 400.0 * 16.0;
    let bound = (1.0 - alpha - beta) * etg;
    let tiny_deficit = evaluate_atg_gate(&AtgGateInput {
        net_id: "tiny_deficit".into(),
        terminal_count: 4,
        hull_perimeter_um: 400.0,
        bit_width: 16,
        alpha,
        beta,
        provisioned_capacity_bit_um: bound - 4.5e-13,
    })
    .unwrap();
    assert_eq!(tiny_deficit.verdict, AtgVerdict::WireBoundViolation);
    assert!(tiny_deficit.required_extra_bits >= 1);

    let near_one = evaluate_atg_gate(&AtgGateInput {
        net_id: "near_one_valid".into(),
        terminal_count: 4,
        hull_perimeter_um: 400.0,
        bit_width: 16,
        alpha: 0.5,
        beta: 0.5 - 5e-13,
        provisioned_capacity_bit_um: 1.0,
    })
    .unwrap();
    assert_eq!(near_one.verdict, AtgVerdict::Pass);

    let exact_one = evaluate_atg_gate(&AtgGateInput {
        net_id: "exact_one_collapse".into(),
        terminal_count: 4,
        hull_perimeter_um: 400.0,
        bit_width: 16,
        alpha: 0.6,
        beta: 0.4,
        provisioned_capacity_bit_um: etg,
    })
    .unwrap();
    assert_eq!(exact_one.verdict, AtgVerdict::InformationCollapse);

    let mut tight = r4lal_multi_copy_islands();
    tight.track_capacity = 16;
    let tight_res = run_track2_benchmark(&tight).unwrap();
    assert!(
        !tight_res.atg_summary.all_pass && tight_res.atg_summary.wire_violations > 0,
        "overflowing channel tracks must fail the independent ATG gate"
    );
}

#[test]
fn active_set_trim_qp_certifies_all_four_kkt_conditions() {
    let base = [2800.0, 1200.0, 2600.0, 1400.0];
    let (u_opt, cert) = solve_trim_qp_exact(base, 2500.0, 5000.0, 1e-4);
    assert!(cert.converged && cert.max_residual < 1e-11, "{cert:?}");
    assert!(cert.primal_err < 1e-12 && cert.dual_err < 1e-12);
    let tot: Vec<f64> = (0..4).map(|p| base[p] + u_opt[p]).collect();
    assert!(
        tot.iter().copied().fold(0.0_f64, f64::max)
            - tot.iter().copied().fold(f64::INFINITY, f64::min)
            < 1.0
    );

    let (u_tight, cert_t) = solve_trim_qp_exact(base, 2500.0, 1200.0, 1e-4);
    assert!(
        cert_t.converged && cert_t.max_residual < 1e-11,
        "{cert_t:?}"
    );
    close(u_tight.iter().sum(), 1200.0, 1e-9);
}

#[test]
fn lal2_chains_pass_chain_check_on_import_and_every_output_rotation() {
    assert!(
        from_lal2_chain(
            "bad_ref",
            "cycles 1\nstage s 1 buf missing_ m2_ 10\n",
            4,
            16
        )
        .is_err()
    );

    for (text, spec) in [
        (BCAST_MUX4_CHAIN, bcast_mux4_macro_graph().unwrap()),
        (ADDER4_CHAIN, adder4_macro_graph().unwrap()),
        (BUTTERFLY4_CHAIN, butterfly4_macro_graph().unwrap()),
    ] {
        let res = run_track2_benchmark(&spec).unwrap();
        for method in [
            &res.clock_qp.naive,
            &res.clock_qp.greedy_rotation,
            &res.clock_qp.qp_discrete_5bit,
            &res.clock_qp.qp_discrete_win_s12_8bit,
        ] {
            verify_chain_rotations(text, &method.macro_rotations).unwrap_or_else(|e| {
                panic!("{} {} broke Chain::check: {e}", spec.name, method.method)
            });
        }
    }

    let mut conflict = adder4_macro_graph().unwrap();
    conflict.macros[0].fixed_phase_rotation = Some(0);
    conflict.macros[1].fixed_phase_rotation = Some(1);
    let fp = run_floorplan_comparison(&conflict).unwrap();
    assert_eq!(
        solve_resonant_clock_qp(&conflict, &fp.etg_optimized.origins),
        Err(EtgError::Invalid("conflicting_fixed_phase_rotation"))
    );
}

#[test]
fn track2_suite_honest_baselines_3d_placement_and_qp_verification() {
    let suite = run_track2_suite().unwrap();
    assert_eq!(suite.len(), 7);
    let report = render_track2_report(&suite);
    assert!(report.json.contains("recant.layout.track2_etg_atg_qp.v2"));
    println!("{}", report.markdown);

    for res in &suite {
        let fp = &res.floorplan;
        assert!(fp.etg_optimized.total_cost <= fp.naive.total_cost + 1e-9);
        assert!(fp.etg_optimized.total_cost <= fp.mincut_2way.total_cost + 1e-9);
        assert!(res.atg_summary.all_pass, "{} ATG failed", fp.name);
        let cq = &res.clock_qp;
        assert!(
            cq.qp_kkt.converged && cq.qp_kkt.max_residual < 1e-11,
            "{} KKT failed: {:?}",
            cq.name,
            cq.qp_kkt
        );
        assert!(
            cq.dead008_audit_5bit.reextraction_exact && cq.dead008_audit_5bit.coordinate_coupled
        );
        assert!(
            cq.dead008_audit_8bit.reextraction_exact && cq.dead008_audit_8bit.coordinate_coupled
        );
        let l0 = cq.naive.islands[0].l_tank_nom_h;
        for m in [
            &cq.greedy_rotation,
            &cq.qp_continuous,
            &cq.qp_discrete_5bit,
            &cq.qp_discrete_win_s12_8bit,
        ] {
            close(m.islands[0].l_tank_nom_h, l0, 1e-24);
        }
        assert!(
            cq.qp_discrete_5bit.worst_interphase_detuning_ppm
                <= cq.greedy_rotation.worst_interphase_detuning_ppm + 1e-6
        );
        assert!(
            cq.qp_discrete_win_s12_8bit.worst_interphase_detuning_ppm
                <= cq.greedy_rotation.worst_interphase_detuning_ppm + 1e-6
        );
        assert!(cq.qp_discrete_5bit.total_energy_fj <= cq.greedy_rotation.total_energy_fj + 1e-6);
        assert!(
            cq.qp_discrete_win_s12_8bit.total_energy_fj
                <= cq.greedy_rotation.total_energy_fj + 1e-6
        );
    }

    let sys8 = suite
        .iter()
        .find(|r| r.floorplan.name == "systolic_8x8_r4lal")
        .unwrap();
    assert!(
        sys8.floorplan.naive.metrics.k3_etg_bit_um < 195_000.0,
        "row-major systolic_8x8 must not be artificially scrambled"
    );
    close(sys8.floorplan.macro_count as f64, 64.0, 0.0);

    let h3d = suite
        .iter()
        .find(|r| r.floorplan.name == "hybrid_3d_8")
        .unwrap();
    assert!(
        h3d.floorplan.etg_optimized.metrics.tier_counts[0] > 0
            && h3d.floorplan.etg_optimized.metrics.tier_counts[1] > 0,
        "2-tier 3D spec must place macros on both tiers"
    );
}

#[test]
fn clock_physics_r_wire_q_detuning_inl_and_5bit_power_budget_hold() {
    let mut spec = systolic_4x4_r4lal();
    close(spec.macros[0].power_mw, 0.0054272, 1e-7);
    let fp = run_floorplan_comparison(&spec).unwrap();
    let base = solve_resonant_clock_qp(&spec, &fp.etg_optimized.origins).unwrap();

    spec.wire_r_ohm_per_um *= 4.0;
    let hi_r = solve_resonant_clock_qp(&spec, &fp.etg_optimized.origins).unwrap();
    assert!(
        hi_r.naive.total_energy_fj > base.naive.total_energy_fj,
        "increasing R_wire must strictly increase resistive clock energy"
    );

    let mut q_lo = systolic_4x4_r4lal();
    q_lo.tank_q = 40.0;
    let r_qlo = solve_resonant_clock_qp(&q_lo, &fp.etg_optimized.origins).unwrap();
    let mut q_hi = systolic_4x4_r4lal();
    q_hi.tank_q = 400.0;
    let r_qhi = solve_resonant_clock_qp(&q_hi, &fp.etg_optimized.origins).unwrap();
    assert!((r_qlo.naive.total_energy_fj - r_qhi.naive.total_energy_fj).abs() > 1e-3);

    assert!(
        base.win_s12_inl_interphase_ppm
            > base.qp_discrete_win_s12_8bit.worst_interphase_detuning_ppm + 50.0
    );
    assert!(
        base.five_bit_inl_interphase_ppm
            > base.qp_discrete_5bit.worst_interphase_detuning_ppm + 50.0
    );

    let mut tight_p = r4lal_multi_copy_islands();
    tight_p.max_trim_power_uw_per_island = 0.007;
    let fp_p = run_floorplan_comparison(&tight_p).unwrap();
    let res_p = solve_resonant_clock_qp(&tight_p, &fp_p.etg_optimized.origins).unwrap();
    for isl in &res_p.qp_discrete_5bit.islands {
        assert!(isl.trim_power_uw <= 0.007 + 1e-9);
    }
    for isl in &res_p.qp_discrete_win_s12_8bit.islands {
        assert!(isl.trim_power_uw <= 0.007 + 1e-9);
    }
}

#[test]
fn dead008_and_validation_fail_closed_on_tampering_nan_overlaps_and_overflow() {
    let spec = r4lal_multi_copy_islands();
    let fp = run_floorplan_comparison(&spec).unwrap();
    let qp = solve_resonant_clock_qp(&spec, &fp.etg_optimized.origins).unwrap();
    let bank8 = MimTrimBank::win_s12_8bit(&spec.silicon);

    let mut bad_cap = spec.clone();
    bad_cap.macros[0].intrinsic_phase_cap_ff[0] = f64::NAN;
    assert_eq!(
        solve_resonant_clock_qp(&bad_cap, &fp.etg_optimized.origins),
        Err(EtgError::Invalid("intrinsic_phase_cap_ff"))
    );
    bad_cap.macros[0].intrinsic_phase_cap_ff[0] = f64::INFINITY;
    assert_eq!(
        solve_resonant_clock_qp(&bad_cap, &fp.etg_optimized.origins),
        Err(EtgError::Invalid("intrinsic_phase_cap_ff"))
    );
    bad_cap.macros[0].intrinsic_phase_cap_ff[0] = -1.0;
    assert_eq!(
        solve_resonant_clock_qp(&bad_cap, &fp.etg_optimized.origins),
        Err(EtgError::Invalid("intrinsic_phase_cap_ff"))
    );

    let mut bad_iters = spec.clone();
    bad_iters.iterations = usize::MAX;
    assert_eq!(
        run_floorplan_comparison(&bad_iters),
        Err(EtgError::Limit("iterations"))
    );

    let mut fake_imbal = qp.qp_discrete_win_s12_8bit.clone();
    fake_imbal.islands[0].active_imbalance_pct = 0.0;
    assert!(matches!(
        verify_dead008(&spec, &fp.etg_optimized.origins, &fake_imbal, bank8),
        Err(EtgError::Dead008Violation(_))
    ));
    let mut fake_top = qp.qp_discrete_win_s12_8bit.clone();
    fake_top.worst_active_imbalance_pct = 0.0;
    assert!(matches!(
        verify_dead008(&spec, &fp.etg_optimized.origins, &fake_top, bank8),
        Err(EtgError::Dead008Violation(_))
    ));
    let mut fake_dev = qp.qp_discrete_win_s12_8bit.clone();
    fake_dev.islands[0].c_dev_ff[0] += 50.0;
    assert!(matches!(
        verify_dead008(&spec, &fp.etg_optimized.origins, &fake_dev, bank8),
        Err(EtgError::Dead008Violation(_))
    ));
    let mut fake_trim = qp.qp_discrete_win_s12_8bit.clone();
    fake_trim.islands[0].c_trim_ff[0] += 50.0;
    assert!(matches!(
        verify_dead008(&spec, &fp.etg_optimized.origins, &fake_trim, bank8),
        Err(EtgError::Dead008Violation(_))
    ));
    let mut fake_e = qp.qp_discrete_win_s12_8bit.clone();
    fake_e.islands[0].energy_fj *= 0.5;
    assert!(matches!(
        verify_dead008(&spec, &fp.etg_optimized.origins, &fake_e, bank8),
        Err(EtgError::Dead008Violation(_))
    ));

    let mut fake_code = qp.qp_discrete_win_s12_8bit.clone();
    fake_code.islands[0].trim_codes[0] = 300;
    assert!(matches!(
        verify_dead008(&spec, &fp.etg_optimized.origins, &fake_code, bank8),
        Err(EtgError::Dead008Violation(_))
    ));

    let mut overlapping = fp.etg_optimized.origins.clone();
    let p0 = overlapping[&spec.macros[0].id];
    overlapping.insert(spec.macros[1].id.clone(), p0);
    assert_eq!(
        verify_dead008(&spec, &overlapping, &qp.qp_discrete_win_s12_8bit, bank8),
        Err(EtgError::Overlap)
    );

    let mut reordered = spec.clone();
    reordered.macros.reverse();
    let fp_r = run_floorplan_comparison(&reordered).unwrap();
    let qp_r = solve_resonant_clock_qp(&reordered, &fp_r.etg_optimized.origins).unwrap();
    assert!(qp_r.dead008_audit_8bit.coordinate_coupled);
}

#[test]
fn integrates_with_edition_2028_and_replays_bit_exact() {
    let mut ed2028 = spatial_floorplan::canonical_suite();
    let mesh = ed2028.remove("mesh_3x3").unwrap();
    let lifted = from_spatial_floorplan_spec("ed2028_mesh_3x3", &mesh);
    let r1 = run_track2_benchmark(&lifted).unwrap();
    let r2 = run_track2_benchmark(&lifted).unwrap();
    assert_eq!(r1, r2);
    let j1 = render_track2_report(&run_track2_suite().unwrap());
    let j2 = render_track2_report(&run_track2_suite().unwrap());
    assert_eq!(j1, j2);
    println!("{}", j1.json);
}
