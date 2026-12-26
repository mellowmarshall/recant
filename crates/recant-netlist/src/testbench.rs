//! Executable IEEE 1364 gate models and forward/inverse checks.
//!
//! The scheduled cell library in [`crate::verilog`] describes connectivity
//! only. Here continuous assignments implement the same Boolean operations.
//! The inverse is expanded on fresh inputs so common subexpression folding
//! cannot connect a restored output straight to the original stimulus.

use std::fmt::Write;

use recant_mir::{invert, ir::Module};
use recant_spice::lal2_chain::Op;

use crate::bits::{Word, expand_with};
use crate::gates::{Bit, Gate, Graph};
use crate::netlist::Netlist;
use crate::timing::analyze_verilog;
use crate::verilog::{is_top_module_name, is_verilog_ident};

fn validate(
    net: &Netlist,
    module: &Module,
    name: &str,
    vectors: &[Vec<u32>],
) -> Result<(), String> {
    if !is_top_module_name(name) || net.vars.iter().any(|v| !is_verilog_ident(v)) {
        return Err("invalid Verilog identifier".into());
    }
    if net.vars.is_empty() || net.vars != module.vars || !(1..=32).contains(&net.width) {
        return Err("invalid store or word width".into());
    }
    if vectors.is_empty() || vectors.iter().any(|v| v.len() != net.vars.len()) {
        return Err("expected nonempty vectors with one word per variable".into());
    }
    for words in [&net.start, &net.mid, &net.end] {
        if words.len() != net.vars.len() || words.iter().any(|word| word.len() != net.width) {
            return Err("inconsistent port width".into());
        }
    }
    analyze_verilog(net).map_err(|e| e.to_string())?;
    for (i, node) in net.graph.nodes.iter().enumerate() {
        if let Gate::Op { ins, .. } = &node.gate
            && ins
                .iter()
                .any(|b| matches!(b, Bit::Node { id, .. } if *id >= i))
        {
            return Err(format!(
                "wire {i} precedes a dependency in evaluation order"
            ));
        }
    }
    for (v, word) in net.start.iter().enumerate() {
        for (i, &b) in word.iter().enumerate() {
            match b {
                Bit::Const(false) => {}
                Bit::Node { id, inv: false }
                    if net
                        .graph
                        .nodes
                        .get(id)
                        .is_some_and(|node| node.gate == Gate::Input { var: v, bit: i }) => {}
                _ => return Err(format!("invalid input word {v} bit {i}")),
            }
        }
    }
    net.verify(module, vectors)
}

fn signal(bit: Bit) -> String {
    match bit {
        Bit::Const(value) => format!("1'b{}", u8::from(value)),
        Bit::Node { id, inv } => format!("{}w{id}", if inv { "~" } else { "" }),
    }
}

fn emit_model(out: &mut String, name: &str, width: usize, graph: &Graph, words: &[Word]) {
    let msb = words.len() * width - 1;
    let _ = writeln!(
        out,
        "module {name}(input [{msb}:0] din, output [{msb}:0] dout);"
    );
    let roots: Vec<_> = words.iter().flatten().copied().collect();
    let live = graph.live(&roots);
    for (i, node) in graph.nodes.iter().enumerate() {
        if !live[i] {
            continue;
        }
        let expr = match &node.gate {
            Gate::Input { var, bit } => format!("din[{}]", var * width + bit),
            Gate::Op { op, ins } => {
                let pin = |j: usize| signal(ins[j]);
                match op {
                    Op::Buf => pin(0),
                    Op::And => format!("{} & {}", pin(0), pin(1)),
                    Op::Xor => format!("{} ^ {}", pin(0), pin(1)),
                    Op::Mux => format!("{} ? {} : {}", pin(0), pin(1), pin(2)),
                    Op::Select(_) => unreachable!("unsupported shared bit line"),
                }
            }
        };
        let _ = writeln!(out, "  wire w{i} = {expr};");
    }
    for (i, bit) in roots.into_iter().enumerate() {
        let _ = writeln!(out, "  assign dout[{i}] = {};", signal(bit));
    }
    out.push_str("endmodule\n\n");
}

fn literal(width: usize, words: &[u32]) -> String {
    let parts = words
        .iter()
        .rev()
        .map(|word| format!("{width}'h{word:x}"))
        .collect::<Vec<_>>();
    format!("{{{}}}", parts.join(", "))
}

/// Emit standalone forward and inverse modules and a `tb_<name>` testbench.
/// Verify all golden stores against R-MIR in both directions before emitting
/// any vectors. Word zero occupies the least significant bits of each bus.
pub fn emit_verilog_testbench(
    net: &Netlist,
    module: &Module,
    name: &str,
    vectors: &[Vec<u32>],
) -> Result<String, String> {
    validate(net, module, name, vectors)?;
    let mut inverse = Graph::default();
    let inputs = (0..net.vars.len())
        .map(|v| (0..net.width).map(|b| inverse.input(v, b)).collect())
        .collect();
    let restored = expand_with(
        &mut inverse,
        &invert::proc(&module.main),
        &module.procs,
        net.width,
        inputs,
    )?;
    let mut out = String::new();
    emit_model(&mut out, name, net.width, &net.graph, &net.mid);
    emit_model(
        &mut out,
        &format!("{name}_inverse"),
        net.width,
        &inverse,
        &restored,
    );
    let msb = net.width * net.vars.len() - 1;
    let _ = writeln!(out, "module tb_{name};");
    let _ = writeln!(out, "  reg [{msb}:0] stimulus;");
    let _ = writeln!(out, "  wire [{msb}:0] forward, restored;");
    let _ = writeln!(out, "  {name} dut(.din(stimulus), .dout(forward));");
    let _ = writeln!(
        out,
        "  {name}_inverse undo(.din(forward), .dout(restored));"
    );
    out.push_str("  integer errors = 0;\n  initial begin\n");
    for (index, input) in vectors.iter().enumerate() {
        let mid = net.words(&net.mid, &net.values(input));
        let values = inverse.eval(&|v, b| mid[v] >> b & 1 != 0);
        if net.words(&restored, &values) != *input {
            return Err(format!("standalone inverse failed for vector {index}"));
        }
        let start = literal(net.width, input);
        let expected = literal(net.width, &mid);
        let _ = writeln!(out, "    stimulus = {start};\n    #1;");
        for (bus, want) in [("forward", &expected), ("restored", &start)] {
            let _ = writeln!(out, "    if ({bus} !== {want}) begin");
            out.push_str("      errors = errors + 1;\n");
            let _ = writeln!(
                out,
                "      $display(\"vector {index} {bus} expected %h got %h\", {want}, {bus});"
            );
            out.push_str("    end\n");
        }
    }
    let n = vectors.len();
    let _ = writeln!(out, "    if (errors == 0) $display(\"PASS {n} vectors\");");
    let _ = writeln!(
        out,
        "    else $display(\"FAIL {n} vectors, %0d errors\", errors);"
    );
    out.push_str("    $finish;\n  end\nendmodule\n");
    Ok(out)
}
