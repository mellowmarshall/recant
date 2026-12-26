//! Clocked structural Verilog with one named register block per cell.
//! Local macros keep both designs synthesizable without external library
//! modules. Each phase step is one rising edge, starting at phi1. The bench
//! samples after nonblocking updates and poisons the bus after launch.

mod inverse;
mod validate;

use crate::adiabatic::{AdiabaticCellKind as Kind, AdiabaticNetlist};
use crate::adiabatic_sim::{encode_words, eval_backward, eval_forward};
use crate::balanced_signoff::BalancedPair;
use std::fmt::Write;
pub use validate::validate_balanced_verilog;

/// Input and reference output buses checked on both schedules in both directions.
pub struct DifferentialBench<'a> {
    pair: &'a BalancedPair<'a>,
    vectors: Vec<(String, String)>,
}

fn literal(bits: &[bool]) -> String {
    let binary: String = bits
        .iter()
        .rev()
        .map(|&b| if b { '1' } else { '0' })
        .collect();
    format!("{}'b{binary}", bits.len())
}

impl<'a> DifferentialBench<'a> {
    /// Compute golden outputs from the original graph. Check each schedule
    /// against them and recover its input from its own simulated result.
    pub fn new(pair: &'a BalancedPair<'a>, inputs: &[Vec<u32>]) -> Result<Self, String> {
        if inputs.is_empty() {
            return Err("differential verification needs at least one vector".into());
        }
        let mut vectors = Vec::with_capacity(inputs.len());
        for (index, words) in inputs.iter().enumerate() {
            let input = encode_words(pair.baseline, words).map_err(|e| e.to_string())?;
            let mut expected = None;
            for (design, _, net) in pair.designs() {
                let error = |e| format!("{design} vector {index}: {e}");
                let output = eval_forward(net, &input).map_err(error)?.output_bits;
                if expected.as_ref().is_some_and(|gold| *gold != output) {
                    return Err(format!("forward mismatch for vector {index}"));
                }
                if eval_backward(net, &output).map_err(error)?.input_bits != input {
                    return Err(format!("reverse mismatch for {design} vector {index}"));
                }
                expected = Some(output);
            }
            vectors.push((literal(&input), literal(&expected.unwrap())));
        }
        Ok(Self { pair, vectors })
    }

    /// Cross-check the dual-rail results against independent reference stores.
    pub fn check_reference(&self, stores: &[Vec<u32>]) -> Result<(), String> {
        if stores.len() != self.vectors.len() {
            return Err("reference vector count mismatch".into());
        }
        for (index, (store, (_, golden))) in stores.iter().zip(&self.vectors).enumerate() {
            let bits = encode_words(self.pair.baseline, store).map_err(|e| e.to_string())?;
            if literal(&bits) != *golden {
                return Err(format!("reference mismatch at vector {index}"));
            }
        }
        Ok(())
    }
}

const MODELS: [(Kind, &str, &str); 7] = [
    (Kind::Buffer, "a,q", "q <= a;"),
    (Kind::Inv, "a,q", "q <= ~a;"),
    (Kind::AndOr, "a,b,q", "q <= a & b;"),
    (Kind::NandNor, "a,b,q", "q <= ~(a & b);"),
    (Kind::XorXnor, "a,b,q", "q <= a ^ b;"),
    (Kind::Mux2, "a,b,c,q", "q <= a ? b : c;"),
    (
        Kind::Fredkin,
        "a,b,c,q,r,s",
        "q <= a; r <= a ? c : b; s <= a ? b : c;",
    ),
];

fn library(pair: &BalancedPair<'_>, define: bool) -> String {
    let mut out = String::new();
    for (kind, pins, logic) in MODELS {
        let model = kind.spice_cell_name(pair.baseline.family);
        if define {
            let _ = writeln!(
                out,
                "`define rc_{model}(id,clk,{pins}) always @(posedge clk) begin : id {logic} end"
            );
        } else {
            let _ = writeln!(out, "`undef rc_{model}");
        }
    }
    out
}

fn pipeline(out: &mut String, pair: &BalancedPair<'_>, design: &str, net: &AdiabaticNetlist) {
    let msb = net.inputs.len() - 1;
    let _ = write!(out, "module {}_{design}(", pair.name);
    for k in 0..pair.phases {
        let _ = write!(out, "input phi{k}, ");
    }
    let _ = writeln!(out, "input [{msb}:0] din, output [{msb}:0] dout);");
    for (bit, w) in net.inputs.iter().enumerate() {
        let _ = writeln!(out, "  wire w{} = din[{bit}];", w.0);
    }
    for w in &net.scratch_inputs {
        let _ = writeln!(out, "  wire w{} = 1'b0;", w.0);
    }
    for (w, value) in &net.const_wires {
        let _ = writeln!(out, "  wire w{} = 1'b{};", w.0, u8::from(*value));
    }
    for stage in &net.stages {
        let s = stage.index;
        let phase = s % pair.phases;
        for (id, cell) in stage.cells.iter().enumerate() {
            for w in &cell.outputs {
                let _ = writeln!(out, "  reg w{};", w.0);
            }
            let model = cell.kind.spice_cell_name(net.family);
            let _ = write!(out, "  `rc_{model}(s{s}_c{id},phi{phase}");
            for w in cell.inputs.iter().chain(&cell.outputs) {
                let _ = write!(out, ",w{}", w.0);
            }
            out.push_str(")\n");
        }
    }
    for (bit, w) in net.outputs.iter().enumerate() {
        let _ = writeln!(out, "  assign dout[{bit}] = w{};", w.0);
    }
    out.push_str("endmodule\n");
}

const DRIVER: &str = r#"  task automatic check_vector;
    input integer index;
    input [bits-1:0] original, golden;
    integer step;
    begin
      clocks = 0;
      stimulus = original;
      #1;
      for (step = 0; step <= last_step; step = step + 1) begin
        if (step != 0) begin
          clocks[step % phases] = 1;
          #1;
          clocks[step % phases] = 0;
          stimulus = {bits{1'bx}};
          #1;
        end
        if (step == baseline_latency) sampled_base = out_base;
        if (step == balanced_latency) sampled_bal = out_bal;
      end
      if (sampled_base !== sampled_bal) $fatal(1, "vector %0d differential mismatch", index);
      if (sampled_base !== golden || sampled_bal !== golden) $fatal(1, "vector %0d forward mismatch", index);
      if (undo_base(sampled_base) !== original || undo_bal(sampled_bal) !== original)
        $fatal(1, "vector %0d reverse mismatch", index);
    end
  endtask
  initial begin
"#;

fn bench_header(pair: &BalancedPair<'_>) -> Result<String, String> {
    let mut out = format!("module {}_diff_tb;\n", pair.name);
    let _ = writeln!(
        out,
        "  localparam integer bits = {};",
        pair.baseline.inputs.len()
    );
    let _ = writeln!(out, "  localparam integer phases = {};", pair.phases);
    for (design, _, net) in pair.designs() {
        let _ = writeln!(
            out,
            "  localparam integer {design}_latency = {};",
            net.terminal_stage()
        );
    }
    out.push_str("  localparam integer last_step = baseline_latency > balanced_latency ? baseline_latency : balanced_latency;\n");
    out.push_str("  reg [phases-1:0] clocks;\n  reg [bits-1:0] stimulus, sampled_base, sampled_bal;\n  wire [bits-1:0] out_base, out_bal;\n");
    for (design, tag, net) in pair.designs() {
        let _ = write!(out, "  {}_{design} dut_{tag}(", pair.name);
        for k in 0..pair.phases {
            let _ = write!(out, ".phi{k}(clocks[{k}]), ");
        }
        let _ = writeln!(out, ".din(stimulus), .dout(out_{tag}));");
        out.push_str(&inverse::function(net, tag)?);
    }
    Ok(out)
}

const FINISH: &str = "    $finish;\n  end\nendmodule\n";

/// Emit three modules. No external primitive library or stimulus file is needed.
pub fn emit_balanced_verilog(bench: &DifferentialBench<'_>) -> Result<String, String> {
    let pair = bench.pair;
    let mut out = library(pair, true);
    for (design, _, net) in pair.designs() {
        pipeline(&mut out, pair, design, net);
    }
    out.push_str(&library(pair, false));
    out.push_str(&bench_header(pair)?);
    out.push_str(DRIVER);
    for (index, (input, expected)) in bench.vectors.iter().enumerate() {
        let _ = writeln!(out, "    check_vector({index}, {input}, {expected});");
    }
    out.push_str(FINISH);
    Ok(out)
}
