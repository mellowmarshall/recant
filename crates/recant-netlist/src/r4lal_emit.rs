#![doc = "Working structural and behavioral Verilog-2001 exporter for bijective R4LAL-2W netlists."]

use std::fmt::Write;

use crate::r4lal::{R4lalCellKind, R4lalNetlist};
use crate::verilog::is_verilog_ident;

pub use crate::r4lal_spice::{emit_r4lal_spice, emit_r4lal_subckt_library};

fn is_r4lal_top_name(name: &str) -> bool {
    is_verilog_ident(name) && !R4lalCellKind::ALL.iter().any(|k| k.cell_name() == name)
}

fn wire_name(id: usize, in_map: &[Option<usize>], out_map: &[Option<usize>]) -> String {
    if let Some(i) = in_map[id] {
        return format!("in_{i}");
    }
    if let Some(j) = out_map[id] {
        return format!("out_{j}");
    }
    format!("w_{id}")
}

#[doc = "Canonical input and output port names matching the R4LAL-2W SPICE `.subckt` order."]
pub fn cell_port_names(kind: R4lalCellKind) -> (&'static [&'static str], &'static [&'static str]) {
    match kind {
        R4lalCellKind::Buf | R4lalCellKind::Inv => (&["a"], &["q"]),
        R4lalCellKind::Swap => (&["a", "b"], &["ao", "bo"]),
        R4lalCellKind::Cnot => (&["c", "t"], &["co", "to"]),
        R4lalCellKind::Toffoli => (&["c1", "c2", "t"], &["c1o", "c2o", "to"]),
        R4lalCellKind::Fredkin => (&["c", "a", "b"], &["co", "ao", "bo"]),
        R4lalCellKind::CuccaroMaj => (&["a", "b", "c"], &["maj", "ab", "ac"]),
        R4lalCellKind::CuccaroUma => (&["m", "ab", "ac"], &["a", "s", "c"]),
        R4lalCellKind::Mux => (&["s", "a", "b"], &["so", "q", "d"]),
    }
}

fn write_verilog_cell_body(out: &mut String, kind: R4lalCellKind) {
    match kind {
        R4lalCellKind::Buf => {
            out.push_str(
                "  reg [1:0] q_reg;\n\
  always @(*) begin\n\
    if (!phi[PHASE]) q_reg = 2'b00;\n\
    else if (a != 2'b00) q_reg = a;\n\
  end\n\
  assign q = q_reg;\n",
            );
        }
        R4lalCellKind::Inv => {
            out.push_str(
                "  reg [1:0] q_reg;\n\
  always @(*) begin\n\
    if (!phi[PHASE]) q_reg = 2'b00;\n\
    else if (a != 2'b00) q_reg = {a[0], a[1]};\n\
  end\n\
  assign q = q_reg;\n",
            );
        }
        R4lalCellKind::Swap => {
            out.push_str(
                "  reg [1:0] ao_reg, bo_reg;\n\
  always @(*) begin\n\
    if (!phi[PHASE]) begin\n\
      ao_reg = 2'b00;\n\
      bo_reg = 2'b00;\n\
    end else if (a != 2'b00 && b != 2'b00) begin\n\
      ao_reg = b;\n\
      bo_reg = a;\n\
    end\n\
  end\n\
  assign ao = ao_reg;\n\
  assign bo = bo_reg;\n",
            );
        }
        R4lalCellKind::Cnot => {
            out.push_str(
                "  reg [1:0] co_reg, to_reg;\n\
  always @(*) begin\n\
    if (!phi[PHASE]) begin\n\
      co_reg = 2'b00;\n\
      to_reg = 2'b00;\n\
    end else if (c != 2'b00 && t != 2'b00) begin\n\
      co_reg = c;\n\
      to_reg = {(c[1] & t[0]) | (c[0] & t[1]), (c[0] & t[0]) | (c[1] & t[1])};\n\
    end\n\
  end\n\
  assign co = co_reg;\n\
  assign to = to_reg;\n",
            );
        }
        R4lalCellKind::Toffoli => {
            out.push_str(
                "  reg [1:0] c1o_reg, c2o_reg, to_reg;\n\
  wire flip = c1[1] & c2[1];\n\
  wire keep = c1[0] | (c1[1] & c2[0]);\n\
  always @(*) begin\n\
    if (!phi[PHASE]) begin\n\
      c1o_reg = 2'b00;\n\
      c2o_reg = 2'b00;\n\
      to_reg  = 2'b00;\n\
    end else if (c1 != 2'b00 && c2 != 2'b00 && t != 2'b00) begin\n\
      c1o_reg = c1;\n\
      c2o_reg = c2;\n\
      to_reg  = {(keep & t[1]) | (flip & t[0]), (keep & t[0]) | (flip & t[1])};\n\
    end\n\
  end\n\
  assign c1o = c1o_reg;\n\
  assign c2o = c2o_reg;\n\
  assign to  = to_reg;\n",
            );
        }
        R4lalCellKind::Fredkin => {
            out.push_str(
                "  reg [1:0] co_reg, ao_reg, bo_reg;\n\
  always @(*) begin\n\
    if (!phi[PHASE]) begin\n\
      co_reg = 2'b00;\n\
      ao_reg = 2'b00;\n\
      bo_reg = 2'b00;\n\
    end else if (c != 2'b00 && a != 2'b00 && b != 2'b00) begin\n\
      co_reg = c;\n\
      ao_reg = {(c[0] & a[1]) | (c[1] & b[1]), (c[0] & a[0]) | (c[1] & b[0])};\n\
      bo_reg = {(c[0] & b[1]) | (c[1] & a[1]), (c[0] & b[0]) | (c[1] & a[0])};\n\
    end\n\
  end\n\
  assign co = co_reg;\n\
  assign ao = ao_reg;\n\
  assign bo = bo_reg;\n",
            );
        }
        R4lalCellKind::CuccaroMaj => {
            out.push_str(
                "  reg [1:0] maj_reg, ab_reg, ac_reg;\n\
  wire bc_diff = (b[0] & c[1]) | (b[1] & c[0]);\n\
  always @(*) begin\n\
    if (!phi[PHASE]) begin\n\
      maj_reg = 2'b00;\n\
      ab_reg  = 2'b00;\n\
      ac_reg  = 2'b00;\n\
    end else if (a != 2'b00 && b != 2'b00 && c != 2'b00) begin\n\
      maj_reg = {(b[1] & c[1]) | (bc_diff & a[1]), (b[0] & c[0]) | (bc_diff & a[0])};\n\
      ab_reg  = {(a[1] & b[0]) | (a[0] & b[1]), (a[0] & b[0]) | (a[1] & b[1])};\n\
      ac_reg  = {(a[1] & c[0]) | (a[0] & c[1]), (a[0] & c[0]) | (a[1] & c[1])};\n\
    end\n\
  end\n\
  assign maj = maj_reg;\n\
  assign ab  = ab_reg;\n\
  assign ac  = ac_reg;\n",
            );
        }
        R4lalCellKind::CuccaroUma => {
            out.push_str(
                "  reg [1:0] a_reg, s_reg, c_reg;\n\
  wire av = m[1] ^ (ab[1] & ac[1]);\n\
  wire cv = av ^ ac[1];\n\
  wire sv = cv ^ ab[1];\n\
  always @(*) begin\n\
    if (!phi[PHASE]) begin\n\
      a_reg = 2'b00;\n\
      s_reg = 2'b00;\n\
      c_reg = 2'b00;\n\
    end else if (m != 2'b00 && ab != 2'b00 && ac != 2'b00) begin\n\
      a_reg = {av, ~av};\n\
      s_reg = {sv, ~sv};\n\
      c_reg = {cv, ~cv};\n\
    end\n\
  end\n\
  assign a = a_reg;\n\
  assign s = s_reg;\n\
  assign c = c_reg;\n",
            );
        }
        R4lalCellKind::Mux => {
            out.push_str(
                "  reg [1:0] so_reg, q_reg, d_reg;\n\
  wire dv = a[1] ^ b[1];\n\
  always @(*) begin\n\
    if (!phi[PHASE]) begin\n\
      so_reg = 2'b00;\n\
      q_reg  = 2'b00;\n\
      d_reg  = 2'b00;\n\
    end else if (s != 2'b00 && a != 2'b00 && b != 2'b00) begin\n\
      so_reg = s;\n\
      q_reg  = s[1] ? b : a;\n\
      d_reg  = {dv, ~dv};\n\
    end\n\
  end\n\
  assign so = so_reg;\n\
  assign q  = q_reg;\n\
  assign d  = d_reg;\n",
            );
        }
    }
}

fn write_verilog_cell_library(out: &mut String) {
    for kind in R4lalCellKind::ALL {
        let (ins, outs) = cell_port_names(kind);
        let _ = write!(
            out,
            "module {} #(parameter PHASE = 0) (\n  input [3:0] phi,\n  input vdd,\n  input vss",
            kind.cell_name()
        );
        for &p in ins {
            let _ = write!(out, ",\n  input [1:0] {p}");
        }
        for &p in outs {
            let _ = write!(out, ",\n  output [1:0] {p}");
        }
        out.push_str("\n);\n");
        write_verilog_cell_body(out, kind);
        out.push_str("endmodule\n\n");
    }
}

#[doc = "Emit behavioral and structural Verilog-2001 simulation model for bijective R4LAL-2W netlists."]
pub fn emit_r4lal_verilog(net: &R4lalNetlist, top: &str) -> Result<String, String> {
    if !is_r4lal_top_name(top) {
        return Err(format!("invalid R4LAL-2W Verilog top name {top:?}"));
    }
    let mut in_map = vec![None; net.wires.len()];
    for (i, &w) in net.inputs.iter().enumerate() {
        in_map[w] = Some(i);
    }
    let mut out_map = vec![None; net.wires.len()];
    for (j, &w) in net.outputs.iter().enumerate() {
        out_map[w] = Some(j);
    }

    let mut out = String::with_capacity(4096 + net.cells.len() * 128);
    write_verilog_cell_library(&mut out);

    let _ = write!(
        out,
        "module {top} (\n  input [3:0] phi,\n  input vdd,\n  input vss"
    );
    for i in 0..net.inputs.len() {
        let _ = write!(out, ",\n  input [1:0] in_{i}");
    }
    for j in 0..net.outputs.len() {
        let _ = write!(out, ",\n  output [1:0] out_{j}");
    }
    out.push_str("\n);\n");

    for w in &net.wires {
        if in_map[w.id].is_none() && out_map[w.id].is_none() {
            let _ = writeln!(out, "  wire [1:0] w_{};", w.id);
        }
    }
    for &sw in &net.scratch_inputs {
        if in_map[sw].is_none() && out_map[sw].is_none() {
            let _ = writeln!(out, "  assign w_{sw} = phi[0] ? 2'b01 : 2'b00;");
        }
    }

    for cell in &net.cells {
        let (ins, outs) = cell_port_names(cell.kind);
        let _ = write!(
            out,
            "  {} #(.PHASE({})) u_s{}_l{}_c{} (.phi(phi), .vdd(vdd), .vss(vss)",
            cell.kind.cell_name(),
            cell.phase.index(),
            cell.stage,
            cell.bit_lane,
            cell.id
        );
        for (&p, &w) in ins.iter().zip(&cell.inputs) {
            let wn = wire_name(w, &in_map, &out_map);
            let _ = write!(out, ", .{p}({wn})");
        }
        for (&p, &w) in outs.iter().zip(&cell.outputs) {
            let wn = wire_name(w, &in_map, &out_map);
            let _ = write!(out, ", .{p}({wn})");
        }
        out.push_str(");\n");
    }

    for (j, &w) in net.outputs.iter().enumerate() {
        if let Some(i) = in_map[w] {
            let _ = writeln!(out, "  assign out_{j} = in_{i};");
        }
    }
    out.push_str("endmodule\n");
    Ok(out)
}
