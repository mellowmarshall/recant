#![doc = "Deterministic 2D layout for Clements MZI photonic mesh diagrams."]

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use super::{OpticalAbsorber, OpticalMeshSpec, OpticalMeshSummary, OpticalMziKind, WaveguideRole};

pub(crate) const LEFT_MARGIN: f64 = 144.0;
pub(crate) const RIGHT_MARGIN: f64 = 40.0;
pub(crate) const TOP_HEADER: f64 = 128.0;
pub(crate) const BOTTOM_MARGIN: f64 = 36.0;
pub(crate) const RAIL_PAIR_GAP: f64 = 18.0;
pub(crate) const BIT_GAP: f64 = 30.0;
pub(crate) const COL_PITCH: f64 = 132.0;
pub(crate) const LANE_STEP: f64 = 108.0;
pub(crate) const COL_SIDE_PAD: f64 = 18.0;
pub(crate) const COL_GAP: f64 = 12.0;
pub(crate) const MZI_WIDTH: f64 = 96.0;
pub(crate) const ABSORBER_WIDTH: f64 = 68.0;
pub(crate) const MIN_CANVAS_WIDTH: f64 = 820.0;

#[doc = "Resolved geometry of one horizontal dual-rail waveguide track."]
#[derive(Clone, Debug, PartialEq)]
pub struct WaveguideGeom {
    #[doc = "Physical rail index."]
    pub rail: usize,
    #[doc = "Logical bit index."]
    pub bit: usize,
    #[doc = "Polarity rail index (`0` or `1`)."]
    pub rail_in_bit: u8,
    #[doc = "Primary data or ancilla role."]
    pub role: WaveguideRole,
    #[doc = "Display rail label."]
    pub label: String,
    #[doc = "Vertical coordinate in SVG user units."]
    pub y: f64,
    #[doc = "Left waveguide start coordinate."]
    pub x1: f64,
    #[doc = "Right waveguide end coordinate."]
    pub x2: f64,
}

#[doc = "Resolved geometry of one optical column guide band."]
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnGeom {
    #[doc = "Zero-based optical column index."]
    pub index: usize,
    #[doc = "Left coordinate of the column band."]
    pub x: f64,
    #[doc = "Width of the column band."]
    pub width: f64,
    #[doc = "Horizontal center coordinate of the column."]
    pub cx: f64,
    #[doc = "Number of 2x2 MZIs placed in this column."]
    pub mzi_count: usize,
    #[doc = "Number of O-E-O absorbers placed in this column."]
    pub absorber_count: usize,
    #[doc = "Maximum single-path swap crossings in this column."]
    pub crossings: usize,
}

#[doc = "Resolved geometry of one 2x2 MZI phase-shifter block."]
#[derive(Clone, Debug, PartialEq)]
pub struct MziGeom {
    #[doc = "Deterministic zero-based MZI index across the mesh."]
    pub index: usize,
    #[doc = "Optical column index."]
    pub column: usize,
    #[doc = "Photonic MZI primitive role."]
    pub kind: OpticalMziKind,
    #[doc = "Short label displayed on the block."]
    pub label: String,
    #[doc = "Formatted `(theta, phi)` phase label."]
    pub phase_label: String,
    #[doc = "Upper coupled waveguide rail index."]
    pub rail_a: usize,
    #[doc = "Lower coupled waveguide rail index."]
    pub rail_b: usize,
    #[doc = "Optional electro-optic control logical bit."]
    pub control: Option<usize>,
    #[doc = "Internal phase angle theta in radians."]
    pub theta: f64,
    #[doc = "External phase angle phi in radians."]
    pub phi: f64,
    #[doc = "Left box edge in user units."]
    pub x: f64,
    #[doc = "Top box edge in user units."]
    pub y: f64,
    #[doc = "Box width in user units."]
    pub width: f64,
    #[doc = "Box height in user units."]
    pub height: f64,
    #[doc = "Vertical coordinate of the upper coupled rail."]
    pub rail_a_y: f64,
    #[doc = "Vertical coordinate of the lower coupled rail."]
    pub rail_b_y: f64,
    #[doc = "Vertical coordinate of the control bit `|1>` rail when controlled."]
    pub control_y: Option<f64>,
    #[doc = "Number of intermediate rails crossed by non-adjacent coupling."]
    pub intermediate_crossings: usize,
}

#[doc = "Resolved geometry of one planar waveguide crossing intersection."]
#[derive(Clone, Debug, PartialEq)]
pub struct CrossingGeom {
    #[doc = "Optical column index."]
    pub column: usize,
    #[doc = "Originating MZI index."]
    pub mzi_index: usize,
    #[doc = "Upper coupled rail index."]
    pub rail_a: usize,
    #[doc = "Lower coupled rail index."]
    pub rail_b: usize,
    #[doc = "Intermediate crossed rail index."]
    pub crossed_rail: usize,
    #[doc = "Horizontal intersection coordinate."]
    pub x: f64,
    #[doc = "Vertical intersection coordinate."]
    pub y: f64,
}

#[doc = "Resolved geometry of one O-E-O absorption sink block."]
#[derive(Clone, Debug, PartialEq)]
pub struct AbsorberGeom {
    #[doc = "Optical column index."]
    pub column: usize,
    #[doc = "Absorbed logical bit index."]
    pub bit: usize,
    #[doc = "Absorbed `|0>` rail index."]
    pub rail_0: usize,
    #[doc = "Absorbed `|1>` rail index."]
    pub rail_1: usize,
    #[doc = "Left box edge."]
    pub x: f64,
    #[doc = "Top box edge."]
    pub y: f64,
    #[doc = "Box width."]
    pub width: f64,
    #[doc = "Box height."]
    pub height: f64,
}

#[doc = "Resolved geometry of the zero-garbage status badge."]
#[derive(Clone, Debug, PartialEq)]
pub struct BadgeGeom {
    #[doc = "Badge display text."]
    pub text: String,
    #[doc = "True when garbage_bits == 0 and oeo_absorptions == 0."]
    pub zero_garbage: bool,
    #[doc = "Badge left edge."]
    pub x: f64,
    #[doc = "Badge top edge."]
    pub y: f64,
    #[doc = "Badge width."]
    pub width: f64,
    #[doc = "Badge height."]
    pub height: f64,
}

#[doc = "Complete deterministic 2D geometry layout of a Clements MZI photonic mesh."]
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalMeshLayout {
    #[doc = "Mesh or kernel identifier."]
    pub name: String,
    #[doc = "Logical word width in bits."]
    pub width: usize,
    #[doc = "Total SVG canvas width."]
    pub canvas_width: f64,
    #[doc = "Total SVG canvas height."]
    pub canvas_height: f64,
    #[doc = "Physical silicon-photonics summary metrics."]
    pub summary: OpticalMeshSummary,
    #[doc = "Zero-garbage or O-E-O burn status badge."]
    pub badge: BadgeGeom,
    #[doc = "Resolved waveguide track geometries."]
    pub waveguides: Vec<WaveguideGeom>,
    #[doc = "Resolved optical column geometries."]
    pub columns: Vec<ColumnGeom>,
    #[doc = "Resolved 2x2 MZI block geometries."]
    pub mzis: Vec<MziGeom>,
    #[doc = "Resolved planar crossing intersection geometries."]
    pub crossings: Vec<CrossingGeom>,
    #[doc = "Resolved O-E-O absorber geometries."]
    pub absorbers: Vec<AbsorberGeom>,
}

pub(crate) fn format_angle(rad: f64) -> String {
    let eps = 1e-6;
    if rad.abs() < eps {
        "0".to_string()
    } else if (rad - PI).abs() < eps {
        "π".to_string()
    } else if (rad + PI).abs() < eps {
        "-π".to_string()
    } else if (rad - FRAC_PI_2).abs() < eps {
        "π/2".to_string()
    } else if (rad + FRAC_PI_2).abs() < eps {
        "-π/2".to_string()
    } else if (rad - FRAC_PI_4).abs() < eps {
        "π/4".to_string()
    } else if (rad + FRAC_PI_4).abs() < eps {
        "-π/4".to_string()
    } else {
        let s = format!("{rad:.2}");
        if s == "-0.00" { "0.00".to_string() } else { s }
    }
}

pub(crate) fn format_phase(theta: f64, phi: f64) -> String {
    format!("θ={}, φ={}", format_angle(theta), format_angle(phi))
}

struct PlacedMzi {
    cell: super::OpticalMziCell,
    lane: usize,
    box_y: f64,
    box_h: f64,
}

struct PlacedAbsorber {
    abs: OpticalAbsorber,
    lane: usize,
    box_y: f64,
    box_h: f64,
}

struct ColPlan {
    x: f64,
    width: f64,
    num_lanes: usize,
    placed_mzis: Vec<PlacedMzi>,
    placed_abs: Vec<PlacedAbsorber>,
}

fn pick_lane(lane_spans: &mut Vec<Vec<(f64, f64)>>, lo: f64, hi: f64) -> usize {
    let lane = lane_spans
        .iter()
        .position(|spans| spans.iter().all(|&(a, b)| hi <= a || lo >= b))
        .unwrap_or_else(|| {
            lane_spans.push(Vec::new());
            lane_spans.len() - 1
        });
    lane_spans[lane].push((lo, hi));
    lane
}

#[doc = "Compute the deterministic 2D geometric layout for a Clements MZI mesh specification."]
pub fn layout_mesh(spec: &OpticalMeshSpec) -> Result<OpticalMeshLayout, String> {
    spec.validate()?;
    let total_bits = spec.waveguides.len() / 2;
    let track_start = LEFT_MARGIN;
    let stride = RAIL_PAIR_GAP + BIT_GAP;
    let last_rail_y = TOP_HEADER + (total_bits.saturating_sub(1) as f64) * stride + RAIL_PAIR_GAP;
    let canvas_height = (last_rail_y + BOTTOM_MARGIN).max(240.0);

    let mut rail_y = Vec::with_capacity(spec.waveguides.len());
    for wg in &spec.waveguides {
        let y = TOP_HEADER + (wg.bit as f64) * stride + f64::from(wg.rail_in_bit) * RAIL_PAIR_GAP;
        rail_y.push(y);
    }

    let mut col_plans: Vec<ColPlan> = Vec::with_capacity(spec.columns.len());
    let mut cursor_x = track_start + 16.0;
    for col in &spec.columns {
        let mut ordered_mzis = col.mzis.clone();
        ordered_mzis.sort_by_key(|m| (m.rail_a, m.rail_b));
        let mut lane_spans: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut placed_mzis = Vec::with_capacity(ordered_mzis.len());
        for cell in ordered_mzis {
            let ya = rail_y[cell.rail_a];
            let yb = rail_y[cell.rail_b];
            let (box_y, box_h) = if cell.rail_b == cell.rail_a + 1 {
                (ya - 8.0, (yb - ya) + 16.0)
            } else {
                let mid = (ya + yb) * 0.5;
                (mid - 16.0, 32.0)
            };
            let lo = ya.min(box_y) - 4.0;
            let hi = yb.max(box_y + box_h) + 4.0;
            let lane = pick_lane(&mut lane_spans, lo, hi);
            placed_mzis.push(PlacedMzi {
                cell,
                lane,
                box_y,
                box_h,
            });
        }
        let mut ordered_abs = col.absorbers.clone();
        ordered_abs.sort_by_key(|a| a.bit);
        let mut placed_abs = Vec::with_capacity(ordered_abs.len());
        for abs in ordered_abs {
            let y0 = rail_y[2 * abs.bit];
            let y1 = rail_y[2 * abs.bit + 1];
            let box_y = y0 - 7.0;
            let box_h = (y1 - y0) + 14.0;
            let lane = pick_lane(&mut lane_spans, box_y - 4.0, box_y + box_h + 4.0);
            placed_abs.push(PlacedAbsorber {
                abs,
                lane,
                box_y,
                box_h,
            });
        }
        let num_lanes = lane_spans.len().max(1);
        let col_w =
            (num_lanes as f64 * LANE_STEP + COL_SIDE_PAD * 2.0 - 12.0).max(COL_PITCH - COL_GAP);
        col_plans.push(ColPlan {
            x: cursor_x,
            width: col_w,
            num_lanes,
            placed_mzis,
            placed_abs,
        });
        cursor_x += col_w + COL_GAP;
    }

    let content_end = if spec.columns.is_empty() {
        track_start + 16.0 + COL_PITCH
    } else {
        cursor_x
    };
    let canvas_width = (content_end + 24.0 + RIGHT_MARGIN).max(MIN_CANVAS_WIDTH);
    let track_end = canvas_width - RIGHT_MARGIN;

    let waveguides: Vec<WaveguideGeom> = spec
        .waveguides
        .iter()
        .zip(&rail_y)
        .map(|(wg, &y)| WaveguideGeom {
            rail: wg.rail,
            bit: wg.bit,
            rail_in_bit: wg.rail_in_bit,
            role: wg.role,
            label: wg.label.clone(),
            y,
            x1: track_start,
            x2: track_end,
        })
        .collect();

    let mut columns = Vec::with_capacity(spec.columns.len());
    let mut mzis = Vec::with_capacity(spec.summary.mzi_count);
    let mut crossings = Vec::new();
    let mut absorbers = Vec::new();
    let mut next_mzi_index = 0usize;

    for (col, plan) in spec.columns.iter().zip(col_plans) {
        let cx = plan.x + plan.width * 0.5;
        columns.push(ColumnGeom {
            index: col.index,
            x: plan.x,
            width: plan.width,
            cx,
            mzi_count: col.mzis.len(),
            absorber_count: col.absorbers.len(),
            crossings: col.crossings,
        });

        let lane_origin = cx - ((plan.num_lanes as f64 - 1.0) * LANE_STEP) * 0.5;
        for PlacedMzi {
            cell: mzi,
            lane,
            box_y,
            box_h,
        } in plan.placed_mzis
        {
            let idx = next_mzi_index;
            next_mzi_index += 1;
            let ya = rail_y[mzi.rail_a];
            let yb = rail_y[mzi.rail_b];
            let mzi_cx = lane_origin + (lane as f64) * LANE_STEP;
            let box_x = mzi_cx - MZI_WIDTH * 0.5;
            let control_y = mzi.control.map(|c| rail_y[2 * c + 1]);
            let intermediate_crossings = mzi.rail_b.saturating_sub(mzi.rail_a + 1);
            if intermediate_crossings > 0 {
                for (crossed_rail, &cy) in rail_y
                    .iter()
                    .enumerate()
                    .take(mzi.rail_b)
                    .skip(mzi.rail_a + 1)
                {
                    crossings.push(CrossingGeom {
                        column: col.index,
                        mzi_index: idx,
                        rail_a: mzi.rail_a,
                        rail_b: mzi.rail_b,
                        crossed_rail,
                        x: mzi_cx,
                        y: cy,
                    });
                }
            }
            mzis.push(MziGeom {
                index: idx,
                column: col.index,
                kind: mzi.kind,
                label: mzi.kind.short_label().to_string(),
                phase_label: format_phase(mzi.theta, mzi.phi),
                rail_a: mzi.rail_a,
                rail_b: mzi.rail_b,
                control: mzi.control,
                theta: mzi.theta,
                phi: mzi.phi,
                x: box_x,
                y: box_y,
                width: MZI_WIDTH,
                height: box_h,
                rail_a_y: ya,
                rail_b_y: yb,
                control_y,
                intermediate_crossings,
            });
        }

        for PlacedAbsorber {
            abs,
            lane,
            box_y,
            box_h,
        } in plan.placed_abs
        {
            let r0 = 2 * abs.bit;
            let r1 = r0 + 1;
            let abs_cx = lane_origin + (lane as f64) * LANE_STEP;
            absorbers.push(AbsorberGeom {
                column: col.index,
                bit: abs.bit,
                rail_0: r0,
                rail_1: r1,
                x: abs_cx - ABSORBER_WIDTH * 0.5,
                y: box_y,
                width: ABSORBER_WIDTH,
                height: box_h,
            });
        }
    }

    let zero_garbage = spec.is_zero_garbage();
    let badge_text = if zero_garbage {
        "ZERO GARBAGE · UNITARY".to_string()
    } else if spec.summary.garbage_bits > 0 {
        format!(
            "O-E-O BURN · {} GARBAGE BIT{}",
            spec.summary.garbage_bits,
            if spec.summary.garbage_bits == 1 {
                ""
            } else {
                "S"
            }
        )
    } else {
        format!(
            "O-E-O BURN · {} ABSORPTION{}",
            spec.summary.oeo_absorptions,
            if spec.summary.oeo_absorptions == 1 {
                ""
            } else {
                "S"
            }
        )
    };
    let badge_w = (badge_text.chars().count() as f64 * 7.2 + 24.0).max(176.0);
    let badge = BadgeGeom {
        text: badge_text,
        zero_garbage,
        x: canvas_width - RIGHT_MARGIN - badge_w,
        y: 14.0,
        width: badge_w,
        height: 24.0,
    };

    Ok(OpticalMeshLayout {
        name: spec.name.clone(),
        width: spec.width,
        canvas_width,
        canvas_height,
        summary: spec.summary,
        badge,
        waveguides,
        columns,
        mzis,
        crossings,
        absorbers,
    })
}
