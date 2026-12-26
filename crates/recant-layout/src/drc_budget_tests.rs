#![doc = "Tier 1 DRC and parasitic-budget tests on real generated ASAP7 2LAL cells."]

use super::*;
use crate::{generate_in, generate_placed, rules, schematic::Schematic};
use recant_spice::asap7::Flavor;
use recant_spice::audit::{AuditConfig, audit_spice};
use recant_spice::lal2::Family;
use recant_spice::s2lal::Cell;

#[test]
fn real_generated_asap7_2lal_cells_pass_drc_and_report_parasitics() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let unbounded = ParasiticBudget::unbounded();

    let buf = generate_in(&r, Cell::Buffer, Flavor::Sram, 2).expect("tall buffer");
    let inv = generate_in(&r, Cell::Inverter, Flavor::Sram, 2).expect("tall inverter");
    let and_cell = generate_in(&r, Cell::And, Flavor::Sram, 2).expect("tall and");
    let or_cell = generate_in(&r, Cell::Or, Flavor::Sram, 2).expect("tall or");
    let placed_buf = generate_placed(&r, Cell::Buffer, Flavor::Sram).expect("placed buffer");
    let placed_inv = generate_placed(&r, Cell::Inverter, Flavor::Sram).expect("placed inverter");

    for cell in [&buf, &inv, &and_cell, &or_cell, &placed_buf, &placed_inv] {
        let rep = check_generated(cell, &r, &model, &unbounded);
        assert!(
            rep.is_clean(),
            "{} failed DRC: {:?}",
            cell.schematic.name,
            rep.violations
        );
        let s = &rep.summary;
        assert_eq!(s.transistor_count, cell.schematic.fets.len());
        assert_eq!(s.nmos_count + s.pmos_count, s.transistor_count);
        assert!(s.width_nm > 0.0 && s.height_nm > 0.0 && s.area_um2 > 0.0);
        assert!(s.transistor_channel_area_nm2 > 0.0);
        assert!(s.active_diffusion_area_nm2 > s.transistor_channel_area_nm2);
        assert!(s.gate_cap_ff > 0.0 && s.metal_cap_ff > 0.0);
        assert!((s.total_cap_ff - (s.gate_cap_ff + s.metal_cap_ff)).abs() < 1e-12);
        assert!(s.max_net_cap_ff > 0.0 && !s.net_caps_ff.is_empty());
        assert!(s.vias.v0 > 0 && s.vias.v1 > 0);
    }

    let rep_buf = check_generated(&buf, &r, &model, &unbounded);
    let rep_and = check_generated(&and_cell, &r, &model, &unbounded);
    let rep_pbuf = check_generated(&placed_buf, &r, &model, &unbounded);
    assert!(rep_and.summary.area_um2 > rep_buf.summary.area_um2);
    assert!(rep_and.summary.gate_cap_ff > rep_buf.summary.gate_cap_ff);
    assert!(rep_and.summary.total_cap_ff > rep_buf.summary.total_cap_ff);
    let expected_buf_v2: usize = buf
        .routing
        .bridges
        .values()
        .flatten()
        .map(|b| b.v2.len())
        .sum();
    assert_eq!(rep_buf.summary.vias.v2, expected_buf_v2);
    assert_eq!(rep_buf.summary.vias.v2 > 0, rep_buf.summary.m3_cap_ff > 0.0);
    assert!(rep_pbuf.summary.vias.v2 > 0 && rep_pbuf.summary.m3_cap_ff > 0.0);
    assert_eq!(rep_buf, check_generated(&buf, &r, &model, &unbounded));
}

#[test]
fn drc_and_parasitics_follow_modified_rule_file() {
    let custom_text = rules::ASAP7
        .replace("cpp = 54 ", "cpp = 58 ")
        .replace("fin_pitch = 27 ", "fin_pitch = 28 ");
    let r_base = Rules::asap7();
    let r_custom = rules::parse(&custom_text).expect("custom rules");
    let g_base = generate_in(&r_base, Cell::Buffer, Flavor::Lvt, 2).expect("base buffer");
    let g_custom = generate_in(&r_custom, Cell::Buffer, Flavor::Lvt, 2).expect("custom buffer");

    let rep_base = check_generated(
        &g_base,
        &r_base,
        &ParasiticModel::from_rules(&r_base),
        &ParasiticBudget::unbounded(),
    );
    let rep_custom = check_generated(
        &g_custom,
        &r_custom,
        &ParasiticModel::from_rules(&r_custom),
        &ParasiticBudget::unbounded(),
    );
    assert!(rep_base.is_clean(), "{:?}", rep_base.violations);
    assert!(rep_custom.is_clean(), "{:?}", rep_custom.violations);
    assert!(rep_custom.summary.width_nm > rep_base.summary.width_nm);
    assert!(rep_custom.summary.area_um2 > rep_base.summary.area_um2);
    assert!(!check_layout_drc(&g_base.layout, &r_custom).is_empty());
}

#[test]
fn all_layout_schematics_pass_spice_structural_audit() {
    let r = Rules::asap7();
    for cell in Cell::ALL {
        let s = Schematic::lal2(&r, cell, Flavor::Sram);
        let spice = s.spice(&r);
        let cfg = AuditConfig::for_cell(Family::Lal2, cell);
        let rep = audit_spice(&spice, &cfg);
        assert!(
            rep.is_clean(),
            "layout schematic {} failed SPICE audit: {:?}",
            s.name,
            rep.violations
        );
        assert_eq!(rep.subcircuit.as_deref(), Some(s.name.as_str()));
        assert_eq!(rep.transistor_count, s.fets.len());
    }
}

#[test]
fn detects_spacing_width_gate_geometry_and_large_coords() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let unbounded = ParasiticBudget::unbounded();
    let g = generate_in(&r, Cell::Buffer, Flavor::Sram, 2).expect("buffer");

    let mut m1_clash = g.clone();
    let strip = g.routing.accesses[0].shapes.m1;
    let intrude = Rect::new(
        strip.x1 + r.m1_space - 1,
        strip.y0,
        strip.x1 + r.m1_space - 1 + strip.w(),
        strip.y1,
    );
    m1_clash.layout.rects.push((r.layers.m1, intrude));
    assert!(
        check_generated(&m1_clash, &r, &model, &unbounded).count_kind(DrcViolationKind::MinSpacing)
            >= 1
    );

    let mut narrow_m2 = g.clone();
    for (layer, rect) in &mut narrow_m2.layout.rects {
        if *layer == r.layers.m2 {
            rect.y1 = rect.y0 + r.m2_w - 1;
            break;
        }
    }
    assert!(
        check_generated(&narrow_m2, &r, &model, &unbounded).count_kind(DrcViolationKind::MinWidth)
            >= 1
    );

    let mut rail_diff = r.clone();
    rail_diff.rail_w = r.du(14.0);
    let mut narrow_sig_m1 = g.clone();
    for (layer, rect) in &mut narrow_sig_m1.layout.rects {
        if *layer == r.layers.m1 && !is_power_rail(&g.layout, rect) {
            rect.x1 = rect.x0 + r.du(16.0);
            break;
        }
    }
    assert!(
        check_layout_drc(&narrow_sig_m1.layout, &rail_diff)
            .iter()
            .any(|v| v.kind == DrcViolationKind::MinWidth && v.rule == "M1.W.1")
    );

    let mut touching_gates = g.clone();
    let g0 = *g.layout.on(r.layers.gate).next().expect("g0");
    let g_adj = Rect::new(g0.x1, g0.y0, g0.x1 + r.gate_w, g0.y1);
    touching_gates.layout.rects.push((r.layers.gate, g_adj));
    assert!(
        check_layout_drc(&touching_gates.layout, &r)
            .iter()
            .any(|v| v.kind == DrcViolationKind::MinSpacing && v.rule == "GATE.S.1")
    );

    let mut short_gate = g.clone();
    let act0 = *g.layout.on(r.layers.active).next().expect("act0");
    for (layer, rect) in &mut short_gate.layout.rects {
        if *layer == r.layers.gate && rect.x0 >= act0.x0 && rect.x1 <= act0.x1 {
            rect.y1 = (act0.y0 + act0.y1) / 2;
            break;
        }
    }
    assert!(
        check_layout_drc(&short_gate.layout, &r)
            .iter()
            .any(|v| v.kind == DrcViolationKind::MinEnclosure && v.rule == "GATE.ACTIVE.EX.2")
    );

    let mut disjoint_y = Layout {
        name: "disjoint".into(),
        width: 1000,
        height: 2000,
        ..Layout::default()
    };
    disjoint_y
        .rects
        .push((r.layers.active, Rect::new(100, 100, 500, 220)));
    disjoint_y
        .rects
        .push((r.layers.gate, Rect::new(504, 1000, 504 + r.gate_w, 1500)));
    assert!(
        !check_layout_drc(&disjoint_y, &r)
            .iter()
            .any(|v| v.rule == "GATE.ACTIVE.S.4")
    );

    let big = 10_000_000_000i64;
    let mut huge_layout = Layout {
        name: "huge".into(),
        width: big + 5000,
        height: big + 5000,
        ..Layout::default()
    };
    huge_layout
        .rects
        .push((r.layers.lig, Rect::new(100, 100, 300, 100 + r.lig_w)));
    huge_layout.rects.push((
        r.layers.lisd,
        Rect::new(big, big, big + r.lisd_w, big + 200),
    ));
    let _ = check_layout_drc(&huge_layout, &r);
}

#[test]
fn detects_enclosure_followpin_and_short_violations() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let unbounded = ParasiticBudget::unbounded();
    let placed = generate_placed(&r, Cell::Buffer, Flavor::Sram).expect("placed buffer");

    let mut bad_v2_enc = placed.clone();
    for (layer, rect) in &mut bad_v2_enc.layout.rects {
        if *layer == r.layers.m3 {
            rect.y0 += r.v2_m3_end + 1;
            rect.y1 -= r.v2_m3_end + 1;
            break;
        }
    }
    assert!(
        check_generated(&bad_v2_enc, &r, &model, &unbounded)
            .violations
            .iter()
            .any(|v| v.kind == DrcViolationKind::MinEnclosure && v.rule == "V2.M3.EN.2")
    );

    let mut bad_v1_enc = placed.clone();
    bad_v1_enc.layout.rects.push((
        r.layers.v1,
        Rect::square(r.cpp * 2, r.row_height / 2, r.v1_w),
    ));
    assert!(
        check_generated(&bad_v1_enc, &r, &model, &unbounded)
            .count_kind(DrcViolationKind::MinEnclosure)
            >= 1
    );

    let mut fp_bad = placed.clone();
    fp_bad.layout.rects.push((
        r.layers.m2,
        Rect::new(
            r.cpp,
            r.row_height - r.m2_w / 2,
            r.cpp * 3,
            r.row_height + r.m2_w / 2,
        ),
    ));
    assert!(
        check_generated(&fp_bad, &r, &model, &unbounded)
            .count_kind(DrcViolationKind::FollowpinClearance)
            >= 1
    );

    let mut shorted = placed.clone();
    let other_seg = placed.routing.segments["a1h"][0];
    shorted
        .routing
        .segments
        .get_mut("a0h")
        .expect("a0h")
        .push(other_seg);
    assert!(
        check_generated(&shorted, &r, &model, &unbounded)
            .violations
            .iter()
            .any(|v| v.kind == DrcViolationKind::ShortOrOpen && v.rule == "CONNECT")
    );

    let mut lig_short = placed.clone();
    let g0 = *placed.layout.on(r.layers.gate).next().expect("g0");
    let g1 = *placed.layout.on(r.layers.gate).nth(1).expect("g1");
    lig_short.layout.rects.push((
        r.layers.lig,
        Rect::new(g0.x0, r.row_height / 2, g1.x1, r.row_height / 2 + r.lig_w),
    ));
    assert!(
        check_layout_drc(&lig_short.layout, &r)
            .iter()
            .any(|v| v.kind == DrcViolationKind::ShortOrOpen && v.rule == "LIG.GATE.SHORT")
    );
}

#[test]
fn enforces_parasitic_budgets_and_rejects_nan_negative_and_inverted_rects() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let g = generate_in(&r, Cell::And, Flavor::Sram, 2).expect("and");
    let base = summarize_generated(&g, &r, &model);

    let passing = ParasiticBudget {
        max_area_um2: Some(base.area_um2 * 1.05),
        max_gate_cap_ff: Some(base.gate_cap_ff * 1.05),
        max_metal_cap_ff: Some(base.metal_cap_ff * 1.05),
        max_total_cap_ff: Some(base.total_cap_ff * 1.05),
        max_net_cap_ff: Some(base.max_net_cap_ff * 1.05),
    };
    assert!(
        check_generated(&g, &r, &model, &passing)
            .into_result()
            .is_ok()
    );

    let tight = ParasiticBudget {
        max_area_um2: Some(base.area_um2 * 0.5),
        max_gate_cap_ff: Some(base.gate_cap_ff * 0.5),
        max_metal_cap_ff: Some(base.metal_cap_ff * 0.5),
        max_total_cap_ff: Some(base.total_cap_ff * 0.5),
        max_net_cap_ff: Some(base.max_net_cap_ff * 0.5),
    };
    let rep_tight = check_generated(&g, &r, &model, &tight);
    assert_eq!(rep_tight.count_kind(DrcViolationKind::BudgetExceeded), 5);
    assert!(rep_tight.into_result().is_err());

    let nan_budget = ParasiticBudget {
        max_total_cap_ff: Some(f64::NAN),
        max_area_um2: Some(-1.0),
        ..ParasiticBudget::unbounded()
    };
    let rep_nb = check_generated(&g, &r, &model, &nan_budget);
    assert!(rep_nb.count_kind(DrcViolationKind::BudgetExceeded) >= 2);

    let mut nan_model = model.clone();
    nan_model.m2_c_per_um_ff = f64::NAN;
    let rep_nm = check_generated(&g, &r, &nan_model, &ParasiticBudget::unbounded());
    assert!(rep_nm.summary.max_net_cap_ff.is_nan());
    assert!(rep_nm.count_kind(DrcViolationKind::BudgetExceeded) >= 3);

    let mut inv_rect_cell = g.clone();
    inv_rect_cell.layout.rects.push((
        r.layers.m2,
        Rect {
            x0: 500,
            y0: 500,
            x1: 100,
            y1: 100,
        },
    ));
    let inv_sum = summarize_generated(&inv_rect_cell, &r, &model);
    assert!((inv_sum.m2_cap_ff - base.m2_cap_ff).abs() < 1e-12);
}
