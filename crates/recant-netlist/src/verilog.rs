//! The structural-Verilog form of a scheduled netlist. Each 2LAL cell is a
//! module (`lal2_buf`, `lal2_and`, `lal2_xor`, `lal2_mux`) with the eight
//! clocks as `phi[7:0]` and its phase `K` as a parameter; each dual-rail
//! signal is a `[1:0]` bus whose bit `l` is the wire of symbol `l`, so a
//! complement is the bus with its bits swapped. The cells have no body
//! here: their devices are the SPICE deck's. The stage loads of the deck
//! are a test bench's, not the block's, so they are not in this form.

use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain::{Chain, Kind, Op, polarity};

/// The cell module of `op` and its forward input ports.
///
/// # Panics
///
/// On [`Op::Select`]: the register file's shared bit line (#419) is a
/// SPICE deck's only, never in a scheduled netlist.
fn cell(op: Op) -> (&'static str, &'static [&'static str]) {
    match op {
        Op::Buf => ("lal2_buf", &["a"]),
        Op::And => ("lal2_and", &["a", "b"]),
        Op::Xor => ("lal2_xor", &["a", "b"]),
        Op::Mux => ("lal2_mux", &["s", "x", "y"]),
        Op::Select(_) => unreachable!(
            "the shared bit line's select (#419) is a SPICE deck's only, never scheduled"
        ),
    }
}

/// The bus a stage input reads.
fn bus(input: &str) -> String {
    match polarity(input) {
        (x, true) => format!("{{{x}[0], {x}[1]}}"),
        (x, false) => x.to_string(),
    }
}

/// The cell modules.
fn cells() -> String {
    let mut s = String::new();
    for op in [Op::Buf, Op::And, Op::Xor, Op::Mux] {
        let (name, ins) = cell(op);
        let f: Vec<String> = ins.iter().map(|i| format!("f{i}")).collect();
        let r: Vec<String> = ins.iter().map(|i| format!("r{i}")).collect();
        s += &format!(
            "// {op:?}: forward gate on phi[K] reading level K-1 ({}), enabled by phi[K-1];\n\
             // reverse gate on phi[K+2] reading the Bennett copies of level K+1 ({}), enabled by phi[K+3].\n\
             module {name} #(parameter K = 0) (input [7:0] phi, input [1:0] {}, {}, output [1:0] q);\n\
             endmodule\n\n",
            f.join(", "),
            r.join(", "),
            f.join(", "),
            r.join(", ")
        );
    }
    s
}

/// The Verilog of `chain` as module `top`, with the output signals
/// `outputs` as its output ports and its ideal drivers (inputs and end
/// copies) as its input ports.
pub fn verilog(chain: &Chain, top: &str, outputs: &[String]) -> String {
    let driven: Vec<&str> = chain
        .signals
        .iter()
        .filter(|s| s.kind == Kind::Driven)
        .map(|s| s.name.as_str())
        .collect();
    let mut s = cells();
    let mut ports = vec!["input [7:0] phi".to_string()];
    ports.extend(driven.iter().map(|d| format!("input [1:0] {d}")));
    ports.extend(outputs.iter().map(|o| format!("output [1:0] {o}")));
    s += &format!("module {top} (\n  {}\n);\n", ports.join(",\n  "));
    for x in &chain.signals {
        if let Kind::Stage { op, fwd, rev, .. } = &x.kind {
            if !outputs.contains(&x.name) {
                s += &format!("  wire [1:0] {};\n", x.name);
            }
            let (name, ins) = cell(*op);
            let mut conn = vec![".phi(phi)".to_string()];
            for (i, p) in ins.iter().enumerate() {
                conn.push(format!(".f{p}({})", bus(&fwd[i])));
                conn.push(format!(".r{p}({})", bus(&rev[i])));
            }
            conn.push(format!(".q({})", x.name));
            s += &format!(
                "  {name} #(.K({})) u_{} ({});\n",
                x.level.rem_euclid(TICKS as isize),
                x.name,
                conn.join(", ")
            );
        }
    }
    s += "endmodule\n";
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernels::ADDER;
    use crate::netlist::of_kernel;
    use crate::schedule::{chain, output_names, schedule};

    /// One instance per stage, every bus declared once, every input bus a
    /// port or a stage.
    #[test]
    fn every_stage_is_an_instance_of_a_declared_bus() {
        let (_, net) = of_kernel(&ADDER).unwrap();
        let s = schedule(&net);
        let c = chain(&net, &s, &(ADDER.vectors)());
        let outs = output_names(&net, &s, &net.outputs());
        let v = verilog(&c, "adder4", &outs);
        let stages = c.signals.iter().filter(|x| x.kind != Kind::Driven).count();
        assert_eq!(v.matches("  lal2_").count(), stages);
        for x in &c.signals {
            let decl = [
                format!("input [1:0] {},", x.name),
                format!("input [1:0] {}\n", x.name),
                format!("output [1:0] {}", x.name),
                format!("wire [1:0] {};", x.name),
            ];
            let n: usize = decl.iter().map(|d| v.matches(d.as_str()).count()).sum();
            assert_eq!(n, 1, "{}", x.name);
        }
        // the subtractor of the reverse half reads complements
        assert!(v.contains("[0], "));
    }
}
