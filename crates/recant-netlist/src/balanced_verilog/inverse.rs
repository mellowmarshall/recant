//! Compile the data-independent propagation rules of the dual-rail simulator
//! into straight-line inverse functions. Each deduction uses only previously
//! resolved wires, starting at the observed terminal store and known ties.

use crate::adiabatic::{AdiabaticCellKind as Kind, AdiabaticNetlist, WireId};
use std::fmt::Write;

struct Solver {
    known: Vec<bool>,
    ready: Vec<WireId>,
    body: String,
}

impl Solver {
    fn set(&mut self, w: WireId, value: impl std::fmt::Display) {
        if !self.known[w.0] {
            self.known[w.0] = true;
            self.ready.push(w);
            let _ = writeln!(self.body, "      r[{}] = {value};", w.0);
        }
    }

    fn propagate(&mut self, kind: Kind, ins: &[WireId], outs: &[WireId]) {
        let a = ins[0];
        let q = outs[0];
        if ins.iter().all(|w| self.known[w.0]) {
            let arg = |i: usize| ins[i].0;
            match kind {
                Kind::Buffer => self.set(q, format_args!("r[{}]", a.0)),
                Kind::Inv => self.set(q, format_args!("~r[{}]", a.0)),
                Kind::AndOr => self.set(q, format_args!("r[{}] & r[{}]", a.0, arg(1))),
                Kind::NandNor => self.set(q, format_args!("~(r[{}] & r[{}])", a.0, arg(1))),
                Kind::XorXnor => self.set(q, format_args!("r[{}] ^ r[{}]", a.0, arg(1))),
                Kind::Mux2 => self.set(
                    q,
                    format_args!("r[{}] ? r[{}] : r[{}]", a.0, arg(1), arg(2)),
                ),
                Kind::Fredkin => {
                    self.set(q, format_args!("r[{}]", a.0));
                    self.set(
                        outs[1],
                        format_args!("r[{}] ? r[{}] : r[{}]", a.0, arg(2), arg(1)),
                    );
                    self.set(
                        outs[2],
                        format_args!("r[{}] ? r[{}] : r[{}]", a.0, arg(1), arg(2)),
                    );
                }
            }
        }
    }
}

pub(super) fn function(net: &AdiabaticNetlist, tag: &str) -> Result<String, String> {
    let msb = net.inputs.len() - 1;
    let cells: Vec<_> = net.stages.iter().flat_map(|s| &s.cells).collect();
    let mut incident = vec![Vec::new(); net.wires.len()];
    for (index, c) in cells.iter().enumerate() {
        for w in c.inputs.iter().chain(&c.outputs) {
            incident[w.0].push(index);
        }
    }
    let mut solver = Solver {
        known: vec![false; net.wires.len()],
        ready: Vec::new(),
        body: format!(
            "  function automatic [{msb}:0] undo_{tag}(input [{msb}:0] observed);\n    reg [{}:0] r;\n    begin\n",
            net.wires.len() - 1
        ),
    };
    for (bit, &w) in net.outputs.iter().enumerate() {
        solver.set(w, format_args!("observed[{bit}]"));
    }
    for &w in &net.scratch_outputs {
        solver.set(w, "1'b0");
    }
    for &(w, value) in &net.const_wires {
        solver.set(w, format_args!("1'b{}", u8::from(value)));
    }
    for &z in &net.zero_vars {
        for &w in &net.inputs[z * net.width..(z + 1) * net.width] {
            if incident[w.0].is_empty() {
                solver.set(w, "1'b0");
            }
        }
    }
    while let Some(w) = solver.ready.pop() {
        for &index in &incident[w.0] {
            let c = cells[index];
            let (i, o) = (&c.inputs, &c.outputs);
            solver.propagate(c.kind, i, o);
            match c.kind {
                Kind::Buffer | Kind::Inv | Kind::Fredkin => solver.propagate(c.kind, o, i),
                Kind::XorXnor => {
                    solver.propagate(c.kind, &[i[0], o[0]], &i[1..]);
                    solver.propagate(c.kind, &[i[1], o[0]], &i[..1]);
                }
                _ => {}
            }
        }
    }
    for (bit, &w) in net.inputs.iter().enumerate() {
        if !solver.known[w.0] {
            return Err(format!("no structural inverse for {tag} input {bit}"));
        }
        let _ = writeln!(solver.body, "      undo_{tag}[{bit}] = r[{}];", w.0);
    }
    solver.body.push_str("    end\n  endfunction\n");
    Ok(solver.body)
}
