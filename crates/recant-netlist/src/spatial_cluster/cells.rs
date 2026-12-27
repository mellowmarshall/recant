use super::*;
use crate::adiabatic::{AdiabaticCellKind as Kind, AdiabaticFamily, WireId};
use std::fmt::Write;

pub(super) const KINDS: [Kind; 6] = [
    Kind::Buffer,
    Kind::Inv,
    Kind::AndOr,
    Kind::NandNor,
    Kind::XorXnor,
    Kind::Mux2,
];

pub(super) fn name(k: Kind) -> &'static str {
    k.spice_cell_name(AdiabaticFamily::Lal2)
}

pub(super) fn inputs(k: Kind) -> &'static [&'static str] {
    &["at", "af", "bt", "bf", "ct", "cf"][..2 * k.input_arity()]
}

pub(super) fn library(out: &mut String) {
    for kind in KINDS {
        let (t, f) = match kind {
            Kind::Buffer => ("at", "af"),
            Kind::Inv => ("af", "at"),
            Kind::AndOr => ("at & bt", "af | bf"),
            Kind::NandNor => ("af | bf", "at & bt"),
            Kind::XorXnor => ("(at & bf) | (af & bt)", "(at & bt) | (af & bf)"),
            Kind::Mux2 => ("(at & bt) | (af & ct)", "(at & bf) | (af & cf)"),
            Kind::Fredkin => unreachable!(),
        };
        let args = inputs(kind).join(", input ");
        let _ = writeln!(
            out,
            "module {}(input clk, input phi, input {args}, output reg qt, output reg qf);",
            name(kind)
        );
        let _ = writeln!(out, "  always @(posedge clk) qt <= phi & ({t});");
        let _ = writeln!(out, "  always @(posedge clk) qf <= phi & ({f});\nendmodule");
    }
}

pub(super) fn datapath(
    out: &mut String,
    owner: RegionId,
    key: &str,
    regs: &[usize],
    net: &AdiabaticNetlist,
    faults: &mut Vec<String>,
) {
    let mut wires = vec![String::new(); net.wires.len()];
    for (j, w) in net.inputs.iter().enumerate() {
        wires[w.0] = reg_name(owner, regs[j / 32]);
    }
    let pin = |w: WireId, r: &str| {
        if wires[w.0].is_empty() {
            format!("{key}_n{}_{r}", w.0)
        } else {
            format!("{}_{r}[{}]", wires[w.0], w.0 % 32)
        }
    };
    for &(w, value) in &net.const_wires {
        for (r, v) in [("t", value), ("f", !value)] {
            let _ = writeln!(
                out,
                "  wire {};\n  assign {} = 1'b{};",
                pin(w, r),
                pin(w, r),
                u8::from(v)
            );
        }
    }
    for stage in net.stages.iter().skip(1) {
        let enable = format!("{key}_{}_s{}", stage.phase.as_str(), stage.index);
        let _ = writeln!(
            out,
            "  wire {enable};\n  assign {enable} = {key} && stage == {};",
            stage.index - 1
        );
        let mut pairs = Vec::new();
        for cell in &stage.cells {
            let q = cell.outputs[0];
            let (t, f) = (pin(q, "t"), pin(q, "f"));
            pairs.push(format!("({t} ^ {f})"));
            let _ = writeln!(out, "  wire {t};\n  wire {f};");
            let _ = write!(
                out,
                "  {} {key}_g{}(.clk(clk), .phi({enable})",
                name(cell.kind),
                cell.id.0
            );
            for (i, port) in inputs(cell.kind).iter().enumerate() {
                let _ = write!(
                    out,
                    ", .{port}({})",
                    pin(cell.inputs[i / 2], ["t", "f"][i % 2])
                );
            }
            let _ = writeln!(out, ", .qt({t}), .qf({f}));");
        }
        if !pairs.is_empty() {
            faults.push(format!(
                "({key} && stage == {} && !({}))",
                stage.index,
                pairs.join(" & ")
            ));
        }
    }
    for (j, word) in net.outputs.as_chunks::<32>().0.iter().enumerate() {
        for rail in ["t", "f"] {
            let name = format!("{key}_w{j}_{rail}");
            let bits = word
                .iter()
                .rev()
                .map(|&w| pin(w, rail))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(out, "  wire [31:0] {name};\n  assign {name} = {{{bits}}};");
        }
    }
}
