//! Tier 1 tests for multi-row 2LAL/S2LAL macro tile assembly, GDSII export,
//! physical DRC/parasitic signoff, and input-bound enforcement.

use super::*;
use crate::drc_budget::DrcViolationKind;

#[derive(Debug)]
struct GdsSummary {
    header_version: i16,
    lib_name: String,
    str_name: String,
    boundaries: usize,
    texts: usize,
    saw_endstr: bool,
    saw_endlib: bool,
}

fn parse_gds(bytes: &[u8]) -> Result<GdsSummary, String> {
    let mut pos = 0usize;
    let mut header_version = 0i16;
    let mut lib_name = String::new();
    let mut str_name = String::new();
    let mut boundaries = 0usize;
    let mut texts = 0usize;
    let mut saw_endstr = false;
    let mut saw_endlib = false;
    while pos < bytes.len() {
        if pos + 4 > bytes.len() {
            return Err(format!("truncated GDS record header at {pos}"));
        }
        let len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if len < 4 || pos + len > bytes.len() {
            return Err(format!("invalid GDS record len {len} at {pos}"));
        }
        let kind = bytes[pos + 2];
        let dtype = bytes[pos + 3];
        let data = &bytes[pos + 4..pos + len];
        match kind {
            0x00 => {
                if dtype != 2 || data.len() != 2 {
                    return Err("bad HEADER record".to_string());
                }
                header_version = i16::from_be_bytes([data[0], data[1]]);
            }
            0x02 => {
                lib_name = String::from_utf8_lossy(data)
                    .trim_end_matches('\0')
                    .to_string();
            }
            0x06 => {
                str_name = String::from_utf8_lossy(data)
                    .trim_end_matches('\0')
                    .to_string();
            }
            0x08 => boundaries += 1,
            0x0C => texts += 1,
            0x07 => saw_endstr = true,
            0x04 => saw_endlib = true,
            _ => {}
        }
        pos += len;
    }
    if pos != bytes.len() {
        return Err("trailing bytes in GDS stream".to_string());
    }
    Ok(GdsSummary {
        header_version,
        lib_name,
        str_name,
        boundaries,
        texts,
        saw_endstr,
        saw_endlib,
    })
}

#[test]
fn presets_assemble_cleanly_pass_drc_and_export_valid_gds() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let specs = [
        (
            MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram),
            8,
            64,
        ),
        (
            MacroTileSpec::reversible_logic_slice(2, Flavor::Sram),
            4,
            140,
        ),
        (
            MacroTileSpec::reversible_logic_slice(4, Flavor::Sram),
            8,
            280,
        ),
        (
            MacroTileSpec::dual_rail_register_stage(2, Flavor::Sram),
            4,
            96,
        ),
    ];
    for (spec, want_cells, want_fets) in specs {
        let tile = assemble_macro_tile(&spec, &r).expect("assemble preset");
        assert_eq!(tile.placements.len(), want_cells, "{}", spec.name);
        assert_eq!(tile.total_transistors(), want_fets, "{}", spec.name);
        assert_eq!(tile.clock_spines.len(), CLOCK_SPINE_PHASES);
        assert!(tile.power_rails.len() >= 3);
        assert!(tile.power_rails.iter().any(|p| p.net == "vss"));
        assert!(tile.power_rails.iter().any(|p| p.net == "vdd"));
        for p in &tile.placements {
            assert_eq!(p.bbox_du.x0 % r.cpp, 0);
            assert_eq!(p.bbox_du.x1 % r.cpp, 0);
            assert_eq!(p.bbox_du.y0 % r.row_height, 0);
            assert_eq!(p.bbox_du.y1 % r.row_height, 0);
        }
        let report = tile.signoff(&r, &model, &MacroParasiticBudget::unbounded());
        assert!(
            report.is_clean(),
            "{} failed signoff: {:?}",
            spec.name,
            report.violations
        );
        let par = &report.parasitics;
        assert!(par.width_nm > 0.0 && par.height_nm > 0.0 && par.area_um2 > 0.0);
        assert!(par.wirelength_um.m1_signal > 0.0 && par.wirelength_um.m1_power > 0.0);
        assert!(
            par.wirelength_um.m2 > 0.0 && par.wirelength_um.m4 > 0.0 && par.wirelength_um.m5 > 0.0
        );
        assert!(
            par.gate_cap_ff > 0.0 && par.metal_cap_ff > 0.0 && par.total_cap_ff > par.gate_cap_ff
        );
        assert!(par.total_resistance_ohm > 0.0 && par.clock_spine_rc_ps > 0.0);
        assert_eq!(par.v4_count, CLOCK_SPINE_PHASES * tile.macro_rows);

        let gds_a = tile.gds(&r);
        let gds_b = tile.gds(&r);
        assert_eq!(gds_a, gds_b, "GDS output must be byte-deterministic");
        let parsed = parse_gds(&gds_a).expect("valid GDS stream");
        assert_eq!(parsed.header_version, 600);
        assert_eq!(parsed.lib_name, "recant");
        assert_eq!(parsed.str_name, spec.name);
        assert_eq!(parsed.boundaries, tile.layout.rects.len());
        assert_eq!(parsed.texts, tile.layout.labels.len());
        assert!(parsed.saw_endstr && parsed.saw_endlib);
    }
}

#[test]
fn uneven_rows_align_with_filler_and_stay_drc_clean() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let spec = MacroTileSpec {
        name: "lal2_uneven_rows".to_string(),
        flavor: Flavor::Sram,
        rows: vec![
            MacroRowSpec {
                cells: vec![
                    MacroCellKind::Buffer,
                    MacroCellKind::Inverter,
                    MacroCellKind::Buffer,
                ],
            },
            MacroRowSpec {
                cells: vec![MacroCellKind::Inverter],
            },
        ],
        bounds: MacroTileBounds::default(),
    };
    let tile = assemble_macro_tile(&spec, &r).expect("uneven assemble");
    assert!(
        tile.regions
            .iter()
            .any(|reg| reg.role == "filler" && reg.row == 1)
    );
    assert!(
        tile.regions
            .iter()
            .any(|reg| reg.role == "tapcell" && reg.row == 0)
    );
    assert!(
        tile.regions
            .iter()
            .any(|reg| reg.role == "clock_channel" && reg.row == 1)
    );
    let report = tile.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(
        report.is_clean(),
        "uneven tile DRC: {:?}",
        report.violations
    );
}

#[test]
fn signoff_catches_injected_drc_and_parasitic_budget_violations() {
    let r = Rules::asap7();
    let model = ParasiticModel::from_rules(&r);
    let spec = MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram);
    let tile = assemble_macro_tile(&spec, &r).expect("assemble");
    let clean = tile.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(clean.is_clean());

    let mut m1_broken = tile.clone();
    let first_m1 = *tile
        .layout
        .on(r.layers.m1)
        .find(|rect| !is_power_rail(&tile.layout, rect))
        .expect("signal m1");
    let intrude = Rect::new(
        first_m1.x1 + r.m1_space - 1,
        first_m1.y0,
        first_m1.x1 + r.m1_space - 1 + first_m1.w(),
        first_m1.y1,
    );
    m1_broken.layout.rects.push((r.layers.m1, intrude));
    let rep_m1 = m1_broken.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(rep_m1.count_kind(DrcViolationKind::MinSpacing) >= 1);
    assert!(!rep_m1.markers.is_empty());
    assert!(rep_m1.into_result().is_err());

    let mut clk_broken = tile.clone();
    let first_m5 = tile.clock_spines[0].spine_du;
    clk_broken.layout.rects.push((
        r.layers.m5,
        Rect::new(
            first_m5.x1 + r.m5_space - 2,
            first_m5.y0,
            first_m5.x1 + r.m5_space - 2 + r.m5_w,
            first_m5.y1,
        ),
    ));
    let rep_clk = clk_broken.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(
        rep_clk
            .violations
            .iter()
            .any(|v| v.kind == DrcViolationKind::MinSpacing && v.rule == "M5.S.1")
    );

    let mut m4_short = tile.clone();
    let first_m4 = tile.clock_spines[0].branches_du[0];
    m4_short.layout.rects.push((
        r.layers.m4,
        Rect::new(first_m4.x0, first_m4.y1, first_m4.x1, first_m4.y1 + r.m4_w),
    ));
    let rep_m4_short = m4_short.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(
        rep_m4_short
            .violations
            .iter()
            .any(|v| v.kind == DrcViolationKind::ShortOrOpen && v.rule == "M4.SHORT")
    );

    let mut m5_short = tile.clone();
    m5_short.layout.rects.push((
        r.layers.m5,
        Rect::new(first_m5.x1, first_m5.y0, first_m5.x1 + r.m5_w, first_m5.y1),
    ));
    let rep_m5_short = m5_short.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(
        rep_m5_short
            .violations
            .iter()
            .any(|v| v.kind == DrcViolationKind::ShortOrOpen && v.rule == "M5.SHORT")
    );

    let mut fp_broken = tile.clone();
    let mid_rail = tile.power_rails[1].y_du;
    fp_broken.layout.rects.push((
        r.layers.m2,
        Rect::new(
            r.cpp * 4,
            mid_rail - r.m2_w / 2,
            r.cpp * 6,
            mid_rail + r.m2_w / 2,
        ),
    ));
    let rep_fp = fp_broken.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(
        rep_fp
            .violations
            .iter()
            .any(|v| v.kind == DrcViolationKind::FollowpinClearance
                && v.rule == "MACRO.M2.FOLLOWPIN")
    );

    let mut nan_r = r.clone();
    nan_r.r_m4_per_um = f64::NAN;
    let rep_nan_r = tile.signoff(&nan_r, &model, &MacroParasiticBudget::unbounded());
    assert!(
        rep_nan_r
            .violations
            .iter()
            .any(|v| v.kind == DrcViolationKind::BudgetExceeded
                && v.rule == "MACRO.BUDGET.RESISTANCE")
    );

    let mut oob_tile = tile.clone();
    oob_tile
        .layout
        .rects
        .push((r.layers.m2, Rect::new(-10, 100, 100, 100 + r.m2_w)));
    let rep_oob = oob_tile.signoff(&r, &model, &MacroParasiticBudget::unbounded());
    assert!(rep_oob.count_kind(DrcViolationKind::OutOfBounds) >= 1);

    let tight = MacroParasiticBudget {
        max_area_um2: Some(clean.parasitics.area_um2 * 0.5),
        max_wirelength_um: Some(clean.parasitics.wirelength_um.total_signal_and_clock() * 0.5),
        max_total_cap_ff: Some(clean.parasitics.total_cap_ff * 0.5),
        max_clock_rc_ps: Some(clean.parasitics.clock_spine_rc_ps * 0.5),
    };
    let rep_tight = tile.signoff(&r, &model, &tight);
    assert_eq!(rep_tight.count_kind(DrcViolationKind::BudgetExceeded), 4);

    let nan_budget = MacroParasiticBudget {
        max_total_cap_ff: Some(f64::NAN),
        max_area_um2: Some(-1.0),
        ..MacroParasiticBudget::unbounded()
    };
    let rep_nan = tile.signoff(&r, &model, &nan_budget);
    assert!(rep_nan.count_kind(DrcViolationKind::BudgetExceeded) >= 2);
}

#[test]
fn validation_rejects_pathological_specs_and_rules_with_typed_errors() {
    let r = Rules::asap7();
    let mut bad_name = MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram);
    bad_name.name = "   ".to_string();
    assert!(matches!(
        assemble_macro_tile(&bad_name, &r),
        Err(MacroTileError::InvalidName(_))
    ));

    let mut zero_bounds = MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram);
    zero_bounds.bounds.max_rows = 0;
    assert!(matches!(
        assemble_macro_tile(&zero_bounds, &r),
        Err(MacroTileError::InvalidBounds { .. })
    ));

    let empty_rows = MacroTileSpec {
        name: "empty".to_string(),
        flavor: Flavor::Sram,
        rows: Vec::new(),
        bounds: MacroTileBounds::default(),
    };
    assert!(matches!(
        assemble_macro_tile(&empty_rows, &r),
        Err(MacroTileError::EmptyGrid(_))
    ));

    let empty_col = MacroTileSpec {
        name: "empty_col".to_string(),
        flavor: Flavor::Sram,
        rows: vec![MacroRowSpec { cells: Vec::new() }],
        bounds: MacroTileBounds::default(),
    };
    assert!(matches!(
        assemble_macro_tile(&empty_col, &r),
        Err(MacroTileError::EmptyGrid(_))
    ));

    let mut too_many_rows = MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram);
    too_many_rows.bounds.max_rows = 1;
    assert!(matches!(
        assemble_macro_tile(&too_many_rows, &r),
        Err(MacroTileError::BoundsExceeded { axis: "rows", .. })
    ));

    let mut too_many_cols = MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram);
    too_many_cols.bounds.max_cols = 2;
    assert!(matches!(
        assemble_macro_tile(&too_many_cols, &r),
        Err(MacroTileError::BoundsExceeded { axis: "cols", .. })
    ));

    let mixed_heights = MacroTileSpec {
        name: "mixed_h".to_string(),
        flavor: Flavor::Sram,
        rows: vec![MacroRowSpec {
            cells: vec![MacroCellKind::Buffer, MacroCellKind::LatchStage],
        }],
        bounds: MacroTileBounds::default(),
    };
    assert!(matches!(
        assemble_macro_tile(&mixed_heights, &r),
        Err(MacroTileError::IncompatibleRowHeight {
            row: 0,
            expected_rows: 2,
            found_rows: 4
        })
    ));

    let mut bad_rules = r.clone();
    bad_rules.cpp = 0;
    assert!(matches!(
        assemble_macro_tile(
            &MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram),
            &bad_rules
        ),
        Err(MacroTileError::InvalidRules(_))
    ));

    let mut neg_space = r.clone();
    neg_space.m4_space = -1;
    assert!(matches!(
        assemble_macro_tile(
            &MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram),
            &neg_space
        ),
        Err(MacroTileError::InvalidRules(_))
    ));

    let mut tight_row = r.clone();
    tight_row.m4_pitch = r.row_height;
    assert!(matches!(
        assemble_macro_tile(
            &MacroTileSpec::adiabatic_buffer_chain_4stage(Flavor::Sram),
            &tight_row
        ),
        Err(MacroTileError::InvalidRules(_))
    ));
}
