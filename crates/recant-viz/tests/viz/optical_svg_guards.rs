use std::f64::consts::PI;

use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_viz::optical_svg::{
    MAX_VIZ_ABSORBERS, MAX_VIZ_COLUMNS, MAX_VIZ_MZIS, MZI_LOSS_DB, MZI_PITCH_CM, OpticalAbsorber,
    OpticalColumn, OpticalMeshSpec, OpticalMeshSummary, OpticalMziCell, OpticalMziKind,
    WAVEGUIDE_LOSS_DB_PER_CM, WaveguideRole, WaveguideTrack, layout_mesh, mesh_from_source,
    render_diagram, render_json, render_svg,
};

use crate::optical_svg::{assert_json_valid, assert_no_overlap_in_same_column};
use crate::xml::parse;

fn sim_dual_rail_mesh(spec: &OpticalMeshSpec, words: &[u32]) -> Vec<u32> {
    let total_bits = spec.waveguides.len() / 2;
    let store_bits = words.len() * spec.width;
    let mut amp: Vec<(f64, f64)> = vec![(0.0, 0.0); spec.waveguides.len()];
    for bit in 0..total_bits {
        let one = if bit < store_bits {
            let v = bit / spec.width;
            let b = bit % spec.width;
            ((words[v] >> b) & 1) == 1
        } else {
            false
        };
        if one {
            amp[2 * bit + 1] = (1.0, 0.0);
        } else {
            amp[2 * bit] = (1.0, 0.0);
        }
    }
    for col in &spec.columns {
        let mut next = amp.clone();
        for m in &col.mzis {
            let active = match m.control {
                None => true,
                Some(c) => {
                    let (re, im) = amp[2 * c + 1];
                    re * re + im * im > 0.5
                }
            };
            if !active {
                continue;
            }
            let (a0, a1) = amp[m.rail_a];
            let (b0, b1) = amp[m.rail_b];
            let half = m.theta * 0.5;
            let (c, s) = (half.cos(), half.sin());
            let (ep_r, ep_i) = (m.phi.cos(), m.phi.sin());
            let (ap_r, ap_i) = (a0 * ep_r - a1 * ep_i, a0 * ep_i + a1 * ep_r);
            let out_a = (c * ap_r - s * b1, c * ap_i + s * b0);
            let out_b = (-s * ap_i + c * b0, s * ap_r + c * b1);
            next[m.rail_a] = out_a;
            next[m.rail_b] = out_b;
        }
        for abs in &col.absorbers {
            next[2 * abs.bit] = (1.0, 0.0);
            next[2 * abs.bit + 1] = (0.0, 0.0);
        }
        amp = next;
    }
    let mut out = vec![0u32; words.len()];
    for bit in 0..total_bits {
        let p0 = amp[2 * bit].0.hypot(amp[2 * bit].1);
        let p1 = amp[2 * bit + 1].0.hypot(amp[2 * bit + 1].1);
        assert!(
            (p0 > 0.99 && p1 < 1e-6) || (p1 > 0.99 && p0 < 1e-6),
            "bit {bit} not basis state: ({p0}, {p1})"
        );
        if bit < store_bits {
            if p1 > 0.5 {
                out[bit / spec.width] |= 1u32 << (bit % spec.width);
            }
        } else {
            assert!(p0 > 0.99, "scratch bit {bit} not uncomputed to 0");
        }
    }
    out
}

#[test]
fn logical_not_and_rotation_mask_match_rmir_semantics() {
    let not_src = "a b\n\nprocedure main\n  b ^= !a\n";
    let not_spec = mesh_from_source("logical_not4", not_src, 4, &[]).expect("logical_not4");
    assert!(not_spec.is_zero_garbage());
    for col in &not_spec.columns {
        for m in &col.mzis {
            assert!(
                !(10..16).contains(&m.rail_a) && !(10..16).contains(&m.rail_b),
                "logical NOT must only target b[0] (rails 8..=9), found MZI on ({}, {})",
                m.rail_a,
                m.rail_b
            );
        }
    }
    let ast = recant_syntax::parse_checked(not_src).expect("parse");
    let m = recant_mir::lower::lower(&ast).expect("lower");
    let checked = wf::check(&m).expect("wf");
    for a in 0..16u32 {
        for b in [0u32, 5, 15] {
            let want = run(&checked, Dir::Forward, 64, 64, &[a, b]).expect("run");
            let got = sim_dual_rail_mesh(&not_spec, &[a, b]);
            assert_eq!(got, want, "logical NOT mismatch for a={a}, b={b}");
        }
    }
    let diag = render_diagram(&not_spec).expect("render logical_not");
    assert_no_overlap_in_same_column(&not_spec);
    assert_json_valid(&diag.json);
    let _ = parse(&diag.svg).expect("strict XML");

    let rot_src = "a\n\nprocedure main\n  a rotl= 33\n";
    let rot_spec = mesh_from_source("rot_mask3", rot_src, 3, &[]).expect("rot_mask3");
    assert!(
        rot_spec.summary.mzi_count > 0,
        "rotl= 33 must mask with k & 31 == 1, not 33 % 3 == 0"
    );
    assert_eq!(sim_dual_rail_mesh(&rot_spec, &[0b001]), vec![0b010]);
    assert_eq!(sim_dual_rail_mesh(&rot_spec, &[0b100]), vec![0b001]);
}

#[test]
fn concentric_swaps_absorbers_and_wide_swap_buses_never_overlap() {
    let concentric = "a b c d\n\nprocedure main\n  a <=> d;\n  b <=> c\n";
    let conc_spec = mesh_from_source("concentric", concentric, 1, &[]).expect("concentric");
    assert_eq!(conc_spec.columns.len(), 1);
    assert_eq!(conc_spec.columns[0].mzis.len(), 4);
    assert_no_overlap_in_same_column(&conc_spec);
    let conc_diag = render_diagram(&conc_spec).expect("concentric render");
    assert_json_valid(&conc_diag.json);
    let _ = parse(&conc_diag.svg).expect("concentric strict XML");

    let swap_burn = "a b c\n\nprocedure main\n  a <=> c;\n  burn b\n";
    let sb_spec = mesh_from_source("swap_burn", swap_burn, 1, &[]).expect("swap_burn");
    assert_eq!(sb_spec.columns.len(), 1);
    assert_eq!(sb_spec.columns[0].mzis.len(), 2);
    assert_eq!(sb_spec.columns[0].absorbers.len(), 1);
    assert_no_overlap_in_same_column(&sb_spec);
    let sb_diag = render_diagram(&sb_spec).expect("swap_burn render");
    assert_json_valid(&sb_diag.json);
    let _ = parse(&sb_diag.svg).expect("swap_burn strict XML");

    let wide_and_mid = "a b c d e f\n\nprocedure main\n  a <=> f;\n  b ^= 1\n";
    let wm_spec = mesh_from_source("wide_mid", wide_and_mid, 1, &[]).expect("wide_mid");
    assert_eq!(wm_spec.columns.len(), 1);
    assert_eq!(wm_spec.columns[0].mzis.len(), 3);
    assert_no_overlap_in_same_column(&wm_spec);
    let wm_laid = layout_mesh(&wm_spec).expect("wide_mid layout");
    let not_box = wm_laid
        .mzis
        .iter()
        .find(|m| m.kind == OpticalMziKind::Not)
        .expect("not");
    for swap in wm_laid
        .mzis
        .iter()
        .filter(|m| m.kind == OpticalMziKind::Swap)
    {
        let bus_x = swap.x + swap.width * 0.5;
        assert!(
            bus_x < not_box.x || bus_x > not_box.x + not_box.width,
            "swap bus x={bus_x} cuts through intermediate NOT box [{}, {}]",
            not_box.x,
            not_box.x + not_box.width
        );
    }
}

#[test]
fn angle_formatting_and_zero_garbage_absorber_badge_polish() {
    let spec = OpticalMeshSpec {
        name: "polish".to_string(),
        width: 1,
        waveguides: vec![
            WaveguideTrack {
                rail: 0,
                bit: 0,
                rail_in_bit: 0,
                role: WaveguideRole::Data,
                label: "a[0] |0>".to_string(),
            },
            WaveguideTrack {
                rail: 1,
                bit: 0,
                rail_in_bit: 1,
                role: WaveguideRole::Data,
                label: "a[0] |1>".to_string(),
            },
        ],
        columns: vec![
            OpticalColumn {
                index: 0,
                mzis: vec![OpticalMziCell {
                    column: 0,
                    rail_a: 0,
                    rail_b: 1,
                    control: None,
                    theta: -0.001,
                    phi: -0.0001,
                    kind: OpticalMziKind::Not,
                }],
                absorbers: Vec::new(),
                crossings: 0,
            },
            OpticalColumn {
                index: 1,
                mzis: Vec::new(),
                absorbers: vec![OpticalAbsorber { column: 1, bit: 0 }],
                crossings: 0,
            },
        ],
        summary: OpticalMeshSummary {
            waveguide_count: 2,
            data_waveguides: 2,
            ancilla_waveguides: 0,
            mzi_count: 1,
            phase_shifter_count: 2,
            optical_depth: 1,
            crossing_count: 0,
            waveguide_propagation_db: MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM,
            insertion_loss_db: MZI_LOSS_DB + MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM,
            garbage_bits: 0,
            oeo_absorptions: 1,
        },
    };
    let diag = render_diagram(&spec).expect("polish render");
    assert_eq!(diag.layout.mzis[0].phase_label, "θ=0.00, φ=0.00");
    assert!(diag.svg.contains("θ=0.00, φ=0.00"));
    assert!(!diag.svg.contains("θ=-0.00"));
    assert!(!diag.svg.contains("φ=-0.00"));
    assert_eq!(diag.layout.badge.text, "O-E-O BURN · 1 ABSORPTION");
    assert!(!diag.layout.badge.text.contains("0 GARBAGE"));
    assert_json_valid(&diag.json);
    let _ = parse(&diag.svg).expect("strict XML");
}

#[test]
fn overflow_resource_caps_dual_rail_and_parallel_hazards_fail_closed() {
    let valid = mesh_from_source("not1", "a\n\nprocedure main\n  a ^= 1\n", 1, &[]).expect("not1");

    let mut nan_theta = valid.clone();
    nan_theta.columns[0].mzis[0].theta = f64::NAN;
    assert!(render_svg(&nan_theta).is_err());
    assert!(render_json(&nan_theta).is_err());

    let mut inf_loss = valid.clone();
    inf_loss.summary.insertion_loss_db = f64::INFINITY;
    assert!(render_svg(&inf_loss).is_err());

    let mut bad_count = valid.clone();
    bad_count.summary.mzi_count = 99;
    assert!(render_svg(&bad_count).is_err());

    let mut alias_ctrl = valid.clone();
    alias_ctrl.columns[0].mzis[0].control = Some(0);
    assert!(render_svg(&alias_ctrl).is_err());

    let mut role_mismatch = valid.clone();
    role_mismatch.waveguides[0].role = WaveguideRole::Ancilla;
    assert!(render_svg(&role_mismatch).is_err());

    let mut collision = valid.clone();
    let dup = collision.columns[0].mzis[0];
    collision.columns[0].mzis.push(dup);
    collision.summary.mzi_count = 2;
    collision.summary.phase_shifter_count = 4;
    assert!(render_svg(&collision).is_err());

    let mut empty_wg = valid.clone();
    empty_wg.waveguides.clear();
    empty_wg.summary.waveguide_count = 0;
    empty_wg.summary.data_waveguides = 0;
    assert!(render_svg(&empty_wg).is_err());

    let mut two_bit =
        mesh_from_source("two", "a b\n\nprocedure main\n  b ^= a\n", 1, &[]).expect("two");
    let mut split_roles = two_bit.clone();
    split_roles.waveguides[0].role = WaveguideRole::Data;
    split_roles.waveguides[1].role = WaveguideRole::Ancilla;
    split_roles.waveguides[2].role = WaveguideRole::Ancilla;
    split_roles.waveguides[3].role = WaveguideRole::Data;
    split_roles.summary.data_waveguides = 2;
    split_roles.summary.ancilla_waveguides = 2;
    assert!(render_svg(&split_roles).is_err());

    let mut ctrl_write_hazard = two_bit.clone();
    ctrl_write_hazard.columns[0].mzis.push(OpticalMziCell {
        column: 0,
        rail_a: 0,
        rail_b: 1,
        control: None,
        theta: PI,
        phi: 0.0,
        kind: OpticalMziKind::Not,
    });
    ctrl_write_hazard.summary.mzi_count = 2;
    ctrl_write_hazard.summary.phase_shifter_count = 4;
    assert!(render_svg(&ctrl_write_hazard).is_err());

    two_bit.columns[0]
        .absorbers
        .push(OpticalAbsorber { column: 0, bit: 0 });
    two_bit.summary.oeo_absorptions = 1;
    assert!(render_svg(&two_bit).is_err());

    let mut too_many_cols = valid;
    too_many_cols.columns = (0..=MAX_VIZ_COLUMNS)
        .map(|index| OpticalColumn {
            index,
            mzis: Vec::new(),
            absorbers: Vec::new(),
            crossings: 0,
        })
        .collect();
    too_many_cols.summary.mzi_count = 0;
    too_many_cols.summary.phase_shifter_count = 0;
    too_many_cols.summary.optical_depth = 0;
    assert!(render_svg(&too_many_cols).is_err());

    let mut too_many_abs = OpticalMeshSpec {
        name: "abs_cap".to_string(),
        width: 1,
        waveguides: too_many_cols.waveguides.clone(),
        columns: Vec::new(),
        summary: too_many_cols.summary,
    };
    too_many_abs.summary.oeo_absorptions = MAX_VIZ_ABSORBERS + 1;
    assert!(render_svg(&too_many_abs).is_err());

    let overflow_sum = format!(
        "clements_mesh ovf\nwidth 1 waveguides 2 data_waveguides {} ancilla_waveguides 3 mzis 0 phase_shifters 0 optical_depth 0 crossings 0 insertion_loss_db 0.0 garbage_bits 0 oeo_absorptions 0\n",
        usize::MAX
    );
    let overflow_bit = format!(
        "clements_mesh ovf_bit\nwidth 1 waveguides 2 data_waveguides 2 ancilla_waveguides 0 mzis 0 phase_shifters 0 optical_depth 0 crossings 0 insertion_loss_db 0.0 garbage_bits 1 oeo_absorptions 1\ncolumn 0 mzis=0 absorbers=1 crossings=0\n  oeo_absorb bit={} rails=(0,1)\n",
        (usize::MAX / 2) + 1
    );
    let odd_roles = "clements_mesh odd_roles\nwidth 1 waveguides 4 data_waveguides 1 ancilla_waveguides 3 mzis 0 phase_shifters 0 optical_depth 0 crossings 0 insertion_loss_db 0.0 garbage_bits 0 oeo_absorptions 0\n";
    let huge_netlist = "clements_mesh huge\nwidth 1 waveguides 999999999 data_waveguides 999999999 ancilla_waveguides 0 mzis 0 phase_shifters 0 optical_depth 0 crossings 0 insertion_loss_db 0.0 garbage_bits 0 oeo_absorptions 0\n";
    let bad_col_netlist = "clements_mesh bad_col\nwidth 1 waveguides 2 data_waveguides 2 ancilla_waveguides 0 mzis 1 phase_shifters 2 optical_depth 1 crossings 0 insertion_loss_db 0.203000 garbage_bits 0 oeo_absorptions 0\ncolumn 0 mzis=2 absorbers=0 crossings=0\n  mzi not rails=(0,1) ctrl=none theta=3.141592654 phi=0.000000000\n";
    let bad_abs_netlist = "clements_mesh bad_abs\nwidth 1 waveguides 2 data_waveguides 2 ancilla_waveguides 0 mzis 0 phase_shifters 0 optical_depth 0 crossings 0 insertion_loss_db 0.000000 garbage_bits 1 oeo_absorptions 1\ncolumn 0 mzis=0 absorbers=1 crossings=0\n  oeo_absorb bit=0 rails=(0,9)\n";
    for bad in [
        "",
        "wrong_header foo",
        &overflow_sum,
        &overflow_bit,
        odd_roles,
        huge_netlist,
        bad_col_netlist,
        bad_abs_netlist,
    ] {
        assert!(OpticalMeshSpec::parse_mesh_netlist(bad).is_err(), "{bad}");
    }

    let mut mzi_flood = String::from(
        "clements_mesh flood\nwidth 1 waveguides 2 data_waveguides 2 ancilla_waveguides 0 mzis 0 phase_shifters 0 optical_depth 0 crossings 0 insertion_loss_db 0.0 garbage_bits 0 oeo_absorptions 0\ncolumn 0 mzis=0 absorbers=0 crossings=0\n",
    );
    for _ in 0..=MAX_VIZ_MZIS {
        mzi_flood.push_str("  mzi not rails=(0,1) ctrl=none theta=3.141592654 phi=0.000000000\n");
    }
    let flood_err = OpticalMeshSpec::parse_mesh_netlist(&mzi_flood).unwrap_err();
    assert!(flood_err.contains("exceeded limit"), "{flood_err}");

    let mut deep_expr = String::from("x");
    for _ in 0..24 {
        deep_expr = format!("({deep_expr} << 1)");
    }
    let deep_src = format!("x y\n\nprocedure main\n  y ^= {deep_expr}\n");
    let deep_err = mesh_from_source("deep_shift", &deep_src, 4, &[]).unwrap_err();
    assert!(deep_err.contains("exceeded"), "{deep_err}");

    assert!(mesh_from_source("bad_width", "a\n\nprocedure main\n  a ^= 1\n", 0, &[]).is_err());
    assert!(
        mesh_from_source(
            "dup_zero",
            "a\n\nprocedure main\n  a ^= 1\n",
            1,
            &["a", "a"]
        )
        .is_err()
    );
}
