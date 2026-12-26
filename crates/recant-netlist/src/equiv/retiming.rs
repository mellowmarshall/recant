use super::{EquivMismatch, Target, lowering, timing};
use crate::adiabatic::{AdiabaticCellKind, AdiabaticNetlist};
use std::collections::HashMap;

#[derive(PartialEq, Eq, Hash)]
enum Signal {
    Input(usize),
    Scratch(usize),
    Constant(bool),
    Gate(AdiabaticCellKind, [usize; 3], usize),
}

#[derive(Default)]
struct Expressions(HashMap<Signal, usize>);

impl Expressions {
    fn intern(&mut self, signal: Signal) -> usize {
        let next = self.0.len() + 1;
        *self.0.entry(signal).or_insert(next)
    }

    fn outputs(&mut self, net: &AdiabaticNetlist) -> Vec<usize> {
        let mut ids = vec![0; net.wires.len()];
        for (i, w) in net.inputs.iter().enumerate() {
            ids[w.0] = self.intern(Signal::Input(i));
        }
        for (i, w) in net.scratch_inputs.iter().enumerate() {
            ids[w.0] = self.intern(Signal::Scratch(i));
        }
        for &(w, value) in &net.const_wires {
            ids[w.0] = self.intern(Signal::Constant(value));
        }
        for cell in net.stages.iter().flat_map(|s| &s.cells) {
            let mut args = [0; 3];
            for (slot, w) in args.iter_mut().zip(&cell.inputs) {
                *slot = ids[w.0];
            }
            for (pin, w) in cell.outputs.iter().enumerate() {
                ids[w.0] = if cell.kind == AdiabaticCellKind::Buffer {
                    args[0]
                } else {
                    self.intern(Signal::Gate(cell.kind, args, pin))
                };
            }
        }
        net.outputs
            .iter()
            .chain(&net.scratch_outputs)
            .map(|w| ids[w.0])
            .collect()
    }
}

/// Prove a buffer-only retiming on all input bits, including scratch results.
/// After timing validation, identical tuples in a shared expression table
/// denote identical dual-rail functions by induction on stage. Only identity
/// buffers are transparent. This deliberately rejects algebraic rewrites.
pub fn verify_retiming(
    original: &AdiabaticNetlist,
    scheduled: &AdiabaticNetlist,
) -> Result<(), EquivMismatch> {
    timing(original)?;
    timing(scheduled)?;
    let mut expressions = Expressions::default();
    if original.family != scheduled.family
        || original.vars != scheduled.vars
        || original.width != scheduled.width
        || original.zero_vars != scheduled.zero_vars
        || original.zero_garbage != scheduled.zero_garbage
        || original.scratch_inputs.len() != scheduled.scratch_inputs.len()
        || expressions.outputs(original) != expressions.outputs(scheduled)
    {
        return Err(lowering(Target::Adiabatic(scheduled.family))(
            "retiming changed a port or output expression".into(),
        ));
    }
    Ok(())
}
