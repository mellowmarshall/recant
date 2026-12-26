#![doc = "Deterministic SPICE `.subckt` and structured JSON exporters for 4-phase adiabatic CMOS netlists."]

use std::fmt::Write;

use crate::adiabatic::{AdiabaticNetlist, WireId};

pub(crate) fn sanitize_spice_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().max(13));
    for ch in raw.chars() {
        if out.is_empty() {
            if ch.is_ascii_alphabetic() || ch == '_' {
                out.push(ch);
            } else if ch.is_ascii_digit() {
                out.push_str("s_");
                out.push(ch);
            }
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "adiabatic_top".to_string()
    } else {
        out
    }
}

fn wire_rail_names(
    net: &AdiabaticNetlist,
    in_index: &[Option<usize>],
    out_index: &[Option<usize>],
    wire: WireId,
) -> (String, String) {
    if let Some(i) = in_index[wire.0] {
        return (format!("in_{i}_t"), format!("in_{i}_f"));
    }
    if let Some(j) = out_index[wire.0] {
        return (format!("out_{j}_t"), format!("out_{j}_f"));
    }
    let id = net.wires[wire.0].id.0;
    (format!("w{id}_t"), format!("w{id}_f"))
}

#[doc = "Export `net` as a deterministic dual-rail 4-phase SPICE `.subckt` netlist."]
pub fn to_spice(net: &AdiabaticNetlist) -> String {
    spice_subcircuit(
        net,
        &sanitize_spice_ident(&net.name),
        &["phi0", "phi1", "phi2", "phi3"],
    )
}

pub(crate) fn spice_subcircuit(net: &AdiabaticNetlist, subckt: &str, clocks: &[&str]) -> String {
    let mut in_index = vec![None; net.wires.len()];
    for (i, &w) in net.inputs.iter().enumerate() {
        if w.0 < in_index.len() {
            in_index[w.0] = Some(i);
        }
    }
    let mut out_index = vec![None; net.wires.len()];
    for (j, &w) in net.outputs.iter().enumerate() {
        if w.0 < out_index.len() {
            out_index[w.0] = Some(j);
        }
    }

    let cap = 256usize
        .saturating_add(net.inputs.len().saturating_mul(20))
        .saturating_add(net.outputs.len().saturating_mul(20))
        .saturating_add((net.metrics.cell_count as usize).saturating_mul(84));
    let mut out = String::with_capacity(cap);
    let _ = writeln!(
        out,
        "* Recant {}-phase adiabatic {} dual-rail CMOS subcircuit",
        clocks.len(),
        net.family.as_str()
    );
    let _ = writeln!(
        out,
        "* subckt: {subckt} | family: {} | stages: {} | cells: {} | buffers: {} | transistors: {} | zero_garbage: {}",
        net.family.as_str(),
        net.metrics.stage_count,
        net.metrics.cell_count,
        net.metrics.buffer_count,
        net.metrics.transistor_count,
        net.zero_garbage
    );
    let _ = write!(out, ".subckt {subckt} {} vdd vss", clocks.join(" "));
    for i in 0..net.inputs.len() {
        let _ = write!(out, " in_{i}_t in_{i}_f");
    }
    for j in 0..net.outputs.len() {
        let _ = write!(out, " out_{j}_t out_{j}_f");
    }
    out.push('\n');

    for (k, &w) in net.scratch_inputs.iter().enumerate() {
        let (rt, rf) = wire_rail_names(net, &in_index, &out_index, w);
        let _ = writeln!(out, "V_anc_{k}_t {rt} vss 0");
        let _ = writeln!(out, "V_anc_{k}_f {rf} vdd 0");
    }
    for (k, &(w, val)) in net.const_wires.iter().enumerate() {
        let (rt, rf) = wire_rail_names(net, &in_index, &out_index, w);
        let (tie_t, tie_f) = if val { ("vdd", "vss") } else { ("vss", "vdd") };
        let _ = writeln!(out, "V_const_{k}_t {rt} {tie_t} 0");
        let _ = writeln!(out, "V_const_{k}_f {rf} {tie_f} 0");
    }

    for stage in net.stages.iter().skip(1) {
        let _ = writeln!(
            out,
            "* stage {} ({})",
            stage.index,
            clocks[stage.index % clocks.len()]
        );
        for (idx, cell) in stage.cells.iter().enumerate() {
            let _ = write!(out, "X_s{}_c{idx}", stage.index);
            for &in_w in &cell.inputs {
                let (rt, rf) = wire_rail_names(net, &in_index, &out_index, in_w);
                let _ = write!(out, " {rt} {rf}");
            }
            for &out_w in &cell.outputs {
                let (rt, rf) = wire_rail_names(net, &in_index, &out_index, out_w);
                let _ = write!(out, " {rt} {rf}");
            }
            let _ = writeln!(
                out,
                " {} vdd vss {}",
                clocks[stage.index % clocks.len()],
                cell.kind.spice_cell_name(net.family)
            );
        }
    }

    for (j, &w) in net.outputs.iter().enumerate() {
        if let Some(i) = in_index[w.0] {
            let _ = writeln!(out, "V_thru_{j}_t in_{i}_t out_{j}_t 0");
            let _ = writeln!(out, "V_thru_{j}_f in_{i}_f out_{j}_f 0");
        }
    }

    let _ = writeln!(out, ".ends {subckt}");
    out
}

pub(crate) fn push_json_escaped(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[doc = "Export a deterministic, properly JSON-escaped structural and resource summary of `net`."]
pub fn to_json(net: &AdiabaticNetlist) -> String {
    let m = &net.metrics;
    let c = &m.cell_counts;
    let mut out = String::with_capacity(512);
    out.push_str("{\n");
    out.push_str("  \"name\": ");
    push_json_escaped(&mut out, &net.name);
    out.push_str(",\n  \"family\": ");
    push_json_escaped(&mut out, net.family.as_str());
    let _ = writeln!(out, ",\n  \"width\": {},", net.width);
    let _ = writeln!(out, "  \"stages\": {},", m.stage_count);
    let _ = writeln!(out, "  \"depth\": {},", m.stage_depth);
    let _ = writeln!(out, "  \"cells\": {},", m.cell_count);
    let _ = writeln!(out, "  \"buffers\": {},", m.buffer_count);
    let _ = writeln!(out, "  \"transistors\": {},", m.transistor_count);
    let _ = writeln!(
        out,
        "  \"phase_histogram\": [{}, {}, {}, {}],",
        m.phase_histogram[0], m.phase_histogram[1], m.phase_histogram[2], m.phase_histogram[3]
    );
    let _ = writeln!(out, "  \"zero_garbage\": {},", net.zero_garbage);
    let _ = writeln!(out, "  \"ancilla_wires\": {},", m.ancilla_wires);
    let _ = writeln!(out, "  \"wires\": {},", m.wire_count);
    let _ = writeln!(out, "  \"inputs\": {},", net.inputs.len());
    let _ = writeln!(out, "  \"outputs\": {},", net.outputs.len());
    out.push_str("  \"cell_counts\": {\n");
    let _ = writeln!(out, "    \"buffer\": {},", c.buffer);
    let _ = writeln!(out, "    \"inv\": {},", c.inv);
    let _ = writeln!(out, "    \"and_or\": {},", c.and_or);
    let _ = writeln!(out, "    \"nand_nor\": {},", c.nand_nor);
    let _ = writeln!(out, "    \"xor_xnor\": {},", c.xor_xnor);
    let _ = writeln!(out, "    \"mux2\": {},", c.mux2);
    let _ = writeln!(out, "    \"fredkin\": {}", c.fredkin);
    out.push_str("  }\n}\n");
    out
}
