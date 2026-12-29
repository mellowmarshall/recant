use crate::{Winding, glass::Spiral};
use serde_json::{Value, json};

pub(crate) const COIL_IDS: [&str; 6] = [
    "coil_1mhz_opt_1_rm6_band",
    "coil_1mhz_opt_2_rm8_3f4_stock",
    "coil_1mhz_opt_3_gf180_250uh",
    "coil_1mhz_opt_4_gf180_480uh",
    "coil_1mhz_opt_5_gf180_750uh",
    "coil_1mhz_air_solenoid_fem",
];

pub(crate) fn coil(i: usize, freq_hz: f64) -> Winding {
    let (core, material, turns, air_gap_mm, strand_diam_mm, strands, standoff_mm, bobbin_sections) = [
        (
            "RM6I",
            "ferroxcube_4c65",
            34,
            1.2695,
            0.03305,
            82,
            0.4626,
            2,
        ),
        ("RM8I", "ferroxcube_3f4", 38, 2.068, 0.03203, 95, 0.5564, 2),
        ("RM8I", "ferroxcube_4c65", 64, 2.068, 0.03212, 84, 0.4851, 2),
        ("RM10I", "ferroxcube_3f4", 77, 2.632, 0.03496, 58, 0.4738, 3),
        (
            "RM10I",
            "ferroxcube_4c65",
            89,
            1.4073,
            0.03363,
            70,
            0.3078,
            3,
        ),
        ("AIR_SOLENOID", "air", 34, 0., 0.0398, 80, 0., 1),
    ][i];
    Winding {
        core: core.into(),
        material: material.into(),
        turns,
        air_gap_mm,
        strand_diam_mm,
        strands,
        standoff_mm,
        bobbin_sections,
        freq_hz,
        v_ac_rms_v: 0.67175,
        ambient_c: 25.,
        air_radius_mm: 11.,
        air_length_mm: 18.,
        worst_case_core_loss: false,
        tan_delta_ins: 0.008,
    }
}

pub(crate) fn winding_design(d: &Winding) -> Value {
    let n = d.strands;
    let gauge = if d.strand_diam_mm < 0.0355 { 48 } else { 46 };
    let label = format!("{n}/{gauge} AWG Litz ({n} x {:.4} mm)", d.strand_diam_mm);
    let mut design = json!({
        "core": d.core,
        "turns": d.turns,
        "strands": n,
        "strand_diam_mm": d.strand_diam_mm,
        "litz_construction": label
    });
    if d.material != "air" {
        let availability = if d.material == "ferroxcube_3f4" {
            "standard_rm_stock"
        } else {
            "custom_rm_or_toroid_grade"
        };
        design.as_object_mut().unwrap().extend(
            json!({
                "material": d.material,
                "material_availability": availability,
                "gap_note": "custom_centerpost_grind",
                "air_gap_mm": d.air_gap_mm,
                "standoff_mm": d.standoff_mm,
                "bobbin_sections": d.bobbin_sections,
                "v_ac_rms_v": d.v_ac_rms_v
            })
            .as_object()
            .unwrap()
            .clone(),
        );
    }
    design
}

pub(crate) fn spiral(i: usize) -> Spiral {
    let (mhz, diameter, width, space, turns, gap) = [
        (250, 1980., 124.86, 39.23, 3.75, 10.),
        (500, 1692.2, 113.44, 36.39, 3.75, 16.09),
        (650, 1528.08, 140., 34.02, 2.75, 18.62),
        (850, 1359.96, 124.95, 32.87, 2.75, 18.76),
        (1000, 1265.55, 115.7, 30.28, 2.75, 20.27),
    ][i];
    Spiral {
        mhz,
        diameter,
        width,
        space,
        turns,
        gap,
    }
}

pub(crate) const FASTHENRY_X_R_DC_OHM: [[f64; 3]; 15] = [
    [25.55, 0.401603, 0.0984993],
    [25.58, 0.431101, 0.113685],
    [40.2845, 0.488, 0.0902891],
    [40.3201, 0.527103, 0.104209],
    [27.5055, 0.313464, 0.0548935],
    [27.527, 0.339297, 0.0633565],
    [31.5819, 0.338218, 0.0543894],
    [31.6056, 0.366204, 0.0627747],
    [35.0184, 0.36018, 0.054743],
    [35.0441, 0.390531, 0.0631828],
    [40.3033, 0.508671, 0.0975265],
    [40.3057, 0.511312, 0.0984704],
    [40.3081, 0.514008, 0.0994387],
    [40.3106, 0.516721, 0.100418],
    [40.3131, 0.519492, 0.101423],
];
pub(crate) const SIGNOFF_MESH_PCT: [[f64; 2]; 16] = [
    [0.626, 0.3753],
    [0.653, 0.5522],
    [1.157, 0.8915],
    [0.559, 1.1112],
    [0.191, 0.7837],
    [0., 1.515],
    [0.614, 0.3304],
    [0.624, 0.4622],
    [0.244, 0.5397],
    [0.759, 0.5613],
    [0.603, 0.6207],
    [0.136, 0.4622],
    [0.093, 0.4622],
    [0.108, 0.4622],
    [0.194, 0.4622],
    [0.303, 0.4622],
];
