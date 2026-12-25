//! The structural-Verilog form of a scheduled netlist. Each 2LAL cell is a
//! module (`lal2_buf`, `lal2_and`, `lal2_xor`, `lal2_mux`) with the eight
//! clocks as `phi[7:0]` and its phase `K` as a parameter; each dual-rail
//! signal is a `[1:0]` bus whose bit `l` is the wire of symbol `l`, so a
//! complement is the bus with its bits swapped. The cells have no body
//! here: their devices are the SPICE deck's. The stage loads of the deck
//! are a test bench's, not the block's, so they are not in this form.

use std::collections::HashSet;
use std::fmt::Write;

use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain::{Chain, Kind, Op, polarity};

use crate::netlist::Netlist;
use crate::schedule::{Schedule, output_names, try_structural_chain};
use crate::structural::{self, Stats};

const VERILOG_KEYWORDS: &[&str] = &[
    "always",
    "and",
    "assign",
    "automatic",
    "begin",
    "buf",
    "bufif0",
    "bufif1",
    "case",
    "casex",
    "casez",
    "cell",
    "cmos",
    "config",
    "deassign",
    "default",
    "defparam",
    "design",
    "disable",
    "edge",
    "else",
    "end",
    "endcase",
    "endconfig",
    "endfunction",
    "endgenerate",
    "endmodule",
    "endprimitive",
    "endspecify",
    "endtable",
    "endtask",
    "event",
    "for",
    "force",
    "forever",
    "fork",
    "function",
    "generate",
    "genvar",
    "highz0",
    "highz1",
    "if",
    "ifnone",
    "incdir",
    "include",
    "initial",
    "inout",
    "input",
    "instance",
    "integer",
    "join",
    "large",
    "liblist",
    "library",
    "localparam",
    "macromodule",
    "medium",
    "module",
    "nand",
    "negedge",
    "nmos",
    "nor",
    "noshowcancelled",
    "not",
    "notif0",
    "notif1",
    "or",
    "output",
    "parameter",
    "pmos",
    "posedge",
    "primitive",
    "pull0",
    "pull1",
    "pulldown",
    "pullup",
    "pulsestyle_ondetect",
    "pulsestyle_onevent",
    "rcmos",
    "real",
    "realtime",
    "reg",
    "release",
    "repeat",
    "rnmos",
    "rpmos",
    "rtran",
    "rtranif0",
    "rtranif1",
    "scalared",
    "showcancelled",
    "signed",
    "small",
    "specify",
    "specparam",
    "strong0",
    "strong1",
    "supply0",
    "supply1",
    "table",
    "task",
    "time",
    "tran",
    "tranif0",
    "tranif1",
    "tri",
    "tri0",
    "tri1",
    "triand",
    "trior",
    "trireg",
    "unsigned",
    "use",
    "uwire",
    "vectored",
    "wait",
    "wand",
    "weak0",
    "weak1",
    "while",
    "wire",
    "wor",
    "xnor",
    "xor",
];

/// Whether `name` is a simple ASCII Verilog-2001 identifier (and not a reserved
/// keyword).
pub fn is_verilog_ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return false;
    }
    VERILOG_KEYWORDS.binary_search(&name).is_err()
}

/// Whether `name` is valid as the top-level module name (a Verilog identifier
/// distinct from the emitted `lal2_*` cell module names).
pub fn is_top_module_name(name: &str) -> bool {
    is_verilog_ident(name) && !matches!(name, "lal2_buf" | "lal2_and" | "lal2_xor" | "lal2_mux")
}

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

fn write_bus(s: &mut String, input: &str) {
    match polarity(input) {
        (x, true) => {
            let _ = write!(s, "{{{x}[0], {x}[1]}}");
        }
        (x, false) => s.push_str(x),
    }
}

fn write_port_list(s: &mut String, prefix: char, ins: &[&str]) {
    for (i, port) in ins.iter().enumerate() {
        if i > 0 {
            s.push_str(", ");
        }
        s.push(prefix);
        s.push_str(port);
    }
}

fn write_cells(s: &mut String) {
    for op in [Op::Buf, Op::And, Op::Xor, Op::Mux] {
        let (name, ins) = cell(op);
        let _ = write!(s, "// {op:?}: forward gate on phi[K] reading level K-1 (");
        write_port_list(s, 'f', ins);
        s.push_str("), enabled by phi[K-1];\n");
        s.push_str("// reverse gate on phi[K+2] reading the Bennett copies of level K+1 (");
        write_port_list(s, 'r', ins);
        s.push_str("), enabled by phi[K+3].\n");
        let _ = write!(
            s,
            "module {name} #(parameter K = 0) (input [7:0] phi, input [1:0] "
        );
        write_port_list(s, 'f', ins);
        s.push_str(", ");
        write_port_list(s, 'r', ins);
        s.push_str(", output [1:0] q);\nendmodule\n\n");
    }
}

/// The Verilog of `chain` as module `top`, with the output signals
/// `outputs` as its output ports and its ideal drivers (inputs and end
/// copies) as its input ports.
pub fn verilog(chain: &Chain, top: &str, outputs: &[String]) -> String {
    let out_set: HashSet<&str> = outputs.iter().map(String::as_str).collect();
    let cap = 1280usize
        .saturating_add(chain.signals.len().saturating_mul(128))
        .saturating_add(outputs.len().saturating_mul(24));
    let mut s = String::with_capacity(cap);
    write_cells(&mut s);
    let _ = write!(s, "module {top} (\n  input [7:0] phi");
    for x in &chain.signals {
        if x.kind == Kind::Driven {
            let _ = write!(s, ",\n  input [1:0] {}", x.name);
        }
    }
    for o in outputs {
        let _ = write!(s, ",\n  output [1:0] {o}");
    }
    s.push_str("\n);\n");
    for x in &chain.signals {
        if let Kind::Stage { op, fwd, rev, .. } = &x.kind {
            if !out_set.contains(x.name.as_str()) {
                let _ = writeln!(s, "  wire [1:0] {};", x.name);
            }
            let (name, ins) = cell(*op);
            let k = x.level.rem_euclid(TICKS as isize);
            let _ = write!(s, "  {name} #(.K({k})) u_{} (.phi(phi)", x.name);
            for (i, p) in ins.iter().enumerate() {
                let _ = write!(s, ", .f{p}(");
                write_bus(&mut s, &fwd[i]);
                let _ = write!(s, "), .r{p}(");
                write_bus(&mut s, &rev[i]);
                s.push(')');
            }
            let _ = writeln!(s, ", .q({}));", x.name);
        }
    }
    s.push_str("endmodule\n");
    s
}

/// Build, structurally check, and emit wave-free structural Verilog and exact
/// [`Stats`] for a scheduled [`Netlist`] at arbitrary depth.
pub fn from_schedule(
    net: &Netlist,
    sched: &Schedule,
    top: &str,
) -> Result<(String, Stats), String> {
    if !is_top_module_name(top) {
        return Err(format!("invalid Verilog top module name {top:?}"));
    }
    let ch = try_structural_chain(net, sched)?;
    let outs = output_names(net, sched, &net.outputs());
    structural::check_chain(&ch, &outs)?;
    let st = structural::stats(net, sched, &ch, outs.len());
    Ok((verilog(&ch, top, &outs), st))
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

    #[test]
    fn verilog_keywords_table_is_strictly_sorted() {
        assert!(VERILOG_KEYWORDS.windows(2).all(|w| w[0] < w[1]));
        assert!(is_top_module_name("chacha_quarter_round"));
        assert!(!is_top_module_name(""));
        assert!(!is_top_module_name("123bad"));
        assert!(!is_top_module_name("foo-bar"));
        assert!(!is_top_module_name("module"));
        assert!(!is_top_module_name("lal2_mux"));
    }
}
