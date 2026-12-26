#![doc = "Deterministic RFC 8259 JSON geometry serializer for Clements MZI mesh layouts."]

use std::fmt::Write;

use super::OPTICAL_SVG_JSON_SCHEMA;
use super::layout::OpticalMeshLayout;
use crate::markup::{Px, push_json_str};

fn push_json_f64(out: &mut String, v: f64) {
    if !v.is_finite() || v.abs() < 5e-10 {
        out.push_str("0.0");
    } else {
        let _ = write!(out, "{v:.9}");
    }
}

#[doc = "Serialize a resolved Clements MZI layout to deterministic RFC 8259 JSON."]
pub fn render_json_from_layout(laid: &OpticalMeshLayout) -> String {
    let s = &laid.summary;
    let mut out = String::with_capacity(
        512 + laid.waveguides.len() * 96 + laid.mzis.len() * 220 + laid.crossings.len() * 96,
    );
    out.push_str("{\"schema\":");
    push_json_str(&mut out, OPTICAL_SVG_JSON_SCHEMA);
    out.push_str(",\"name\":");
    push_json_str(&mut out, &laid.name);
    let _ = write!(
        out,
        ",\"width\":{},\"canvas\":{{\"width\":{},\"height\":{}}},\"summary\":{{\"waveguide_count\":{},\"data_waveguides\":{},\"ancilla_waveguides\":{},\"mzi_count\":{},\"phase_shifter_count\":{},\"optical_depth\":{},\"crossing_count\":{},\"waveguide_propagation_db\":",
        laid.width,
        Px(laid.canvas_width),
        Px(laid.canvas_height),
        s.waveguide_count,
        s.data_waveguides,
        s.ancilla_waveguides,
        s.mzi_count,
        s.phase_shifter_count,
        s.optical_depth,
        s.crossing_count,
    );
    push_json_f64(&mut out, s.waveguide_propagation_db);
    out.push_str(",\"insertion_loss_db\":");
    push_json_f64(&mut out, s.insertion_loss_db);
    let _ = write!(
        out,
        ",\"garbage_bits\":{},\"oeo_absorptions\":{},\"zero_garbage\":{}}},\"badge\":{{\"text\":",
        s.garbage_bits, s.oeo_absorptions, laid.badge.zero_garbage
    );
    push_json_str(&mut out, &laid.badge.text);
    let _ = write!(
        out,
        ",\"zero_garbage\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{}}},\"waveguides\":[",
        laid.badge.zero_garbage,
        Px(laid.badge.x),
        Px(laid.badge.y),
        Px(laid.badge.width),
        Px(laid.badge.height),
    );
    for (i, wg) in laid.waveguides.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"rail\":{},\"bit\":{},\"rail_in_bit\":{},\"role\":",
            wg.rail, wg.bit, wg.rail_in_bit
        );
        push_json_str(&mut out, wg.role.as_str());
        out.push_str(",\"label\":");
        push_json_str(&mut out, &wg.label);
        let _ = write!(
            out,
            ",\"y\":{},\"x1\":{},\"x2\":{}}}",
            Px(wg.y),
            Px(wg.x1),
            Px(wg.x2)
        );
    }
    out.push_str("],\"columns\":[");
    for (i, col) in laid.columns.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"index\":{},\"x\":{},\"width\":{},\"cx\":{},\"mzi_count\":{},\"absorber_count\":{},\"crossings\":{}}}",
            col.index,
            Px(col.x),
            Px(col.width),
            Px(col.cx),
            col.mzi_count,
            col.absorber_count,
            col.crossings
        );
    }
    out.push_str("],\"mzis\":[");
    for (i, m) in laid.mzis.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"index\":{},\"column\":{},\"kind\":",
            m.index, m.column
        );
        push_json_str(&mut out, m.kind.as_str());
        out.push_str(",\"label\":");
        push_json_str(&mut out, &m.label);
        out.push_str(",\"phase_label\":");
        push_json_str(&mut out, &m.phase_label);
        let _ = write!(
            out,
            ",\"rail_a\":{},\"rail_b\":{},\"control\":",
            m.rail_a, m.rail_b
        );
        match m.control {
            Some(c) => {
                let _ = write!(out, "{c}");
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"theta\":");
        push_json_f64(&mut out, m.theta);
        out.push_str(",\"phi\":");
        push_json_f64(&mut out, m.phi);
        let _ = write!(
            out,
            ",\"x\":{},\"y\":{},\"width\":{},\"height\":{},\"rail_a_y\":{},\"rail_b_y\":{},\"control_y\":",
            Px(m.x),
            Px(m.y),
            Px(m.width),
            Px(m.height),
            Px(m.rail_a_y),
            Px(m.rail_b_y),
        );
        match m.control_y {
            Some(cy) => {
                let _ = write!(out, "{}", Px(cy));
            }
            None => out.push_str("null"),
        }
        let _ = write!(
            out,
            ",\"intermediate_crossings\":{}}}",
            m.intermediate_crossings
        );
    }
    out.push_str("],\"crossings\":[");
    for (i, c) in laid.crossings.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"column\":{},\"mzi_index\":{},\"rail_a\":{},\"rail_b\":{},\"crossed_rail\":{},\"x\":{},\"y\":{}}}",
            c.column,
            c.mzi_index,
            c.rail_a,
            c.rail_b,
            c.crossed_rail,
            Px(c.x),
            Px(c.y)
        );
    }
    out.push_str("],\"absorbers\":[");
    for (i, a) in laid.absorbers.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"column\":{},\"bit\":{},\"rail_0\":{},\"rail_1\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{}}}",
            a.column,
            a.bit,
            a.rail_0,
            a.rail_1,
            Px(a.x),
            Px(a.y),
            Px(a.width),
            Px(a.height)
        );
    }
    out.push_str("]}");
    out
}
