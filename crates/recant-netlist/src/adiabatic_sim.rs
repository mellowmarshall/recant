#![doc = "Dual-rail bit-level forward and backward functional simulator with strict `q == !qb` enforcement."]

use recant_mir::ir::{Dir, Module};

use crate::adiabatic::{AdiabaticError, AdiabaticNetlist, WireId};
use crate::adiabatic_prop::{assign_val, eval_cell_dual_rail, propagate_cell};
use crate::kernels::{checked, interpret};
use crate::netlist::Netlist;

#[doc = "Explicit dual-rail logic state `(q, qb)` where every valid signal satisfies `q == !qb`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DualRailVal {
    #[doc = "True (active-high) rail logic value."]
    pub q: bool,
    #[doc = "Complement rail logic value."]
    pub qb: bool,
}

impl DualRailVal {
    #[doc = "Encode a Boolean value into a complementary dual-rail pair `(b, !b)`."]
    pub const fn from_bool(b: bool) -> Self {
        Self { q: b, qb: !b }
    }

    #[doc = "Return true iff the two rails are complementary (`q != qb`)."]
    pub const fn is_valid(self) -> bool {
        self.q != self.qb
    }

    #[doc = "Decode the logical bit while failing closed on any dual-rail violation."]
    pub fn decode(self, wire: WireId) -> Result<bool, AdiabaticError> {
        if !self.is_valid() {
            return Err(AdiabaticError::DualRailViolation {
                wire,
                q: self.q,
                qb: self.qb,
            });
        }
        Ok(self.q)
    }
}

#[doc = "Full dual-rail evaluation trace across every wire and stage of an `AdiabaticNetlist`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdiabaticEval {
    #[doc = "Decoded primary store input bits."]
    pub input_bits: Vec<bool>,
    #[doc = "Decoded primary store output bits."]
    pub output_bits: Vec<bool>,
    #[doc = "Dual-rail `(q, qb)` state observed on every wire in `AdiabaticNetlist::wires`."]
    pub wire_values: Vec<DualRailVal>,
}

#[doc = "Evaluate `net` forward on primary input bits, verifying `q == !qb` on every wire at every stage."]
pub fn eval_forward(
    net: &AdiabaticNetlist,
    inputs: &[bool],
) -> Result<AdiabaticEval, AdiabaticError> {
    if inputs.len() != net.inputs.len() {
        return Err(AdiabaticError::InputLengthMismatch {
            expected: net.inputs.len(),
            found: inputs.len(),
        });
    }
    for &z in &net.zero_vars {
        let base = z * net.width;
        for b in 0..net.width {
            if inputs[base + b] {
                return Err(AdiabaticError::NonZeroAncillaInput {
                    wire: net.inputs[base + b],
                });
            }
        }
    }
    let wire_count = net.wires.len();
    let mut vals: Vec<Option<DualRailVal>> = vec![None; wire_count];
    for (&w, &bit) in net.inputs.iter().zip(inputs) {
        let slot = vals.get_mut(w.0).ok_or(AdiabaticError::WireOutOfRange {
            wire: w,
            wire_count,
        })?;
        *slot = Some(DualRailVal::from_bool(bit));
    }
    for &w in &net.scratch_inputs {
        let slot = vals.get_mut(w.0).ok_or(AdiabaticError::WireOutOfRange {
            wire: w,
            wire_count,
        })?;
        *slot = Some(DualRailVal::from_bool(false));
    }
    for &(w, bit) in &net.const_wires {
        let slot = vals.get_mut(w.0).ok_or(AdiabaticError::WireOutOfRange {
            wire: w,
            wire_count,
        })?;
        *slot = Some(DualRailVal::from_bool(bit));
    }

    let mut in_buf = [DualRailVal::from_bool(false); 3];
    for stage in net.stages.iter().skip(1) {
        for cell in &stage.cells {
            if cell.inputs.len() != cell.kind.input_arity() {
                return Err(AdiabaticError::CellArityMismatch {
                    cell: cell.id,
                    kind: cell.kind,
                    is_output: false,
                    expected: cell.kind.input_arity(),
                    found: cell.inputs.len(),
                });
            }
            if cell.outputs.len() != cell.kind.output_arity() {
                return Err(AdiabaticError::CellArityMismatch {
                    cell: cell.id,
                    kind: cell.kind,
                    is_output: true,
                    expected: cell.kind.output_arity(),
                    found: cell.outputs.len(),
                });
            }
            for (idx, &in_w) in cell.inputs.iter().enumerate() {
                let meta = net.wire(in_w).ok_or(AdiabaticError::WireOutOfRange {
                    wire: in_w,
                    wire_count,
                })?;
                let v = vals[in_w.0].ok_or(AdiabaticError::UndrivenWire {
                    wire: in_w,
                    stage: meta.stage,
                })?;
                if !v.is_valid() {
                    return Err(AdiabaticError::DualRailViolation {
                        wire: in_w,
                        q: v.q,
                        qb: v.qb,
                    });
                }
                in_buf[idx] = v;
            }
            let out_vals = eval_cell_dual_rail(cell, &in_buf[..cell.inputs.len()])?;
            for (idx, &out_w) in cell.outputs.iter().enumerate() {
                let slot = vals
                    .get_mut(out_w.0)
                    .ok_or(AdiabaticError::WireOutOfRange {
                        wire: out_w,
                        wire_count,
                    })?;
                *slot = Some(out_vals[idx]);
            }
        }
    }

    let mut wire_values = Vec::with_capacity(wire_count);
    for (idx, slot) in vals.into_iter().enumerate() {
        let w = WireId(idx);
        let v = slot.ok_or(AdiabaticError::UndrivenWire {
            wire: w,
            stage: net.wires[idx].stage,
        })?;
        if !v.is_valid() {
            return Err(AdiabaticError::DualRailViolation {
                wire: w,
                q: v.q,
                qb: v.qb,
            });
        }
        wire_values.push(v);
    }

    if net.zero_garbage {
        for &w in &net.scratch_outputs {
            let v = *wire_values.get(w.0).ok_or(AdiabaticError::WireOutOfRange {
                wire: w,
                wire_count,
            })?;
            if v.decode(w)? {
                return Err(AdiabaticError::GarbageOnScratchOutput { wire: w });
            }
        }
    }

    let mut output_bits = Vec::with_capacity(net.outputs.len());
    for &w in &net.outputs {
        let v = *wire_values.get(w.0).ok_or(AdiabaticError::WireOutOfRange {
            wire: w,
            wire_count,
        })?;
        output_bits.push(v.decode(w)?);
    }

    Ok(AdiabaticEval {
        input_bits: inputs.to_vec(),
        output_bits,
        wire_values,
    })
}

#[doc = "Invert a `zero_garbage` adiabatic netlist from its terminal outputs back to stage-0 inputs, verifying dual-rail consistency on every wire."]
pub fn eval_backward(
    net: &AdiabaticNetlist,
    outputs: &[bool],
) -> Result<AdiabaticEval, AdiabaticError> {
    if !net.zero_garbage {
        return Err(AdiabaticError::NonReversibleNetlist);
    }
    if outputs.len() != net.outputs.len() {
        return Err(AdiabaticError::InputLengthMismatch {
            expected: net.outputs.len(),
            found: outputs.len(),
        });
    }
    let wire_count = net.wires.len();
    let mut has_reader = vec![false; wire_count];
    for stage in &net.stages {
        for cell in &stage.cells {
            for &in_w in &cell.inputs {
                let slot = has_reader
                    .get_mut(in_w.0)
                    .ok_or(AdiabaticError::WireOutOfRange {
                        wire: in_w,
                        wire_count,
                    })?;
                *slot = true;
            }
        }
    }
    let mut vals: Vec<Option<DualRailVal>> = vec![None; wire_count];
    for (&w, &bit) in net.outputs.iter().zip(outputs) {
        assign_val(&mut vals, w, DualRailVal::from_bool(bit))?;
    }
    for &w in &net.scratch_outputs {
        assign_val(&mut vals, w, DualRailVal::from_bool(false))?;
    }
    for &(w, bit) in &net.const_wires {
        assign_val(&mut vals, w, DualRailVal::from_bool(bit))?;
    }
    for &z in &net.zero_vars {
        let base = z * net.width;
        for b in 0..net.width {
            let w = net.inputs[base + b];
            let read = *has_reader.get(w.0).ok_or(AdiabaticError::WireOutOfRange {
                wire: w,
                wire_count,
            })?;
            if !read {
                assign_val(&mut vals, w, DualRailVal::from_bool(false))?;
            }
        }
    }

    let max_passes = wire_count.saturating_add(2);
    for _ in 0..max_passes {
        let mut changed = false;
        for stage in net.stages.iter().skip(1).rev() {
            for cell in stage.cells.iter().rev() {
                changed |= propagate_cell(&mut vals, cell)?;
            }
        }
        for stage in net.stages.iter().skip(1) {
            for cell in &stage.cells {
                changed |= propagate_cell(&mut vals, cell)?;
            }
        }
        if !changed {
            break;
        }
    }

    let mut input_bits = Vec::with_capacity(net.inputs.len());
    for &w in &net.inputs {
        let v = vals
            .get(w.0)
            .copied()
            .ok_or(AdiabaticError::WireOutOfRange {
                wire: w,
                wire_count,
            })?
            .ok_or(AdiabaticError::BackwardUnderdetermined { wire: w })?;
        input_bits.push(v.decode(w)?);
    }
    for &w in &net.scratch_inputs {
        let v = vals
            .get(w.0)
            .copied()
            .ok_or(AdiabaticError::WireOutOfRange {
                wire: w,
                wire_count,
            })?
            .ok_or(AdiabaticError::BackwardUnderdetermined { wire: w })?;
        if v.decode(w)? {
            return Err(AdiabaticError::NonZeroAncillaInput { wire: w });
        }
    }

    let fwd = eval_forward(net, &input_bits)?;
    if fwd.output_bits != outputs {
        let bad = net
            .outputs
            .iter()
            .zip(fwd.output_bits.iter().zip(outputs))
            .find_map(|(&w, (&got, &want))| (got != want).then_some(w))
            .unwrap_or(WireId(0));
        return Err(AdiabaticError::BackwardContradiction { wire: bad });
    }
    for (idx, resolved) in vals.into_iter().enumerate() {
        if let Some(v) = resolved
            && v != fwd.wire_values[idx]
        {
            return Err(AdiabaticError::BackwardContradiction { wire: WireId(idx) });
        }
    }
    Ok(fwd)
}

#[doc = "Encode store words into flat LSB-first bit order for `eval_forward` / `eval_backward`."]
pub fn encode_words(net: &AdiabaticNetlist, store: &[u32]) -> Result<Vec<bool>, AdiabaticError> {
    if store.len() != net.vars.len() {
        return Err(AdiabaticError::InputLengthMismatch {
            expected: net.vars.len(),
            found: store.len(),
        });
    }
    let mask = net.mask();
    let mut bits = Vec::with_capacity(net.vars.len() * net.width);
    for (v, &word) in store.iter().enumerate() {
        if word & !mask != 0 {
            return Err(AdiabaticError::WordExceedsWidth {
                var: net.vars[v].clone(),
                value: word,
                width: net.width,
            });
        }
        for b in 0..net.width {
            bits.push((word >> b) & 1 == 1);
        }
    }
    Ok(bits)
}

#[doc = "Decode flat LSB-first bits into store words matching `net.vars` and `net.width`."]
pub fn decode_words(net: &AdiabaticNetlist, bits: &[bool]) -> Result<Vec<u32>, AdiabaticError> {
    let expected = net.vars.len() * net.width;
    if bits.len() != expected {
        return Err(AdiabaticError::InputLengthMismatch {
            expected,
            found: bits.len(),
        });
    }
    let mut out = vec![0u32; net.vars.len()];
    for (v, word) in out.iter_mut().enumerate() {
        let base = v * net.width;
        for b in 0..net.width {
            if bits[base + b] {
                *word |= 1u32 << b;
            }
        }
    }
    Ok(out)
}

#[doc = "Run word-level forward dual-rail simulation on `store`."]
pub fn eval_forward_words(
    net: &AdiabaticNetlist,
    store: &[u32],
) -> Result<Vec<u32>, AdiabaticError> {
    let in_bits = encode_words(net, store)?;
    let trace = eval_forward(net, &in_bits)?;
    decode_words(net, &trace.output_bits)
}

#[doc = "Run word-level backward dual-rail inversion on terminal `outputs`."]
pub fn eval_backward_words(
    net: &AdiabaticNetlist,
    outputs: &[u32],
) -> Result<Vec<u32>, AdiabaticError> {
    let out_bits = encode_words(net, outputs)?;
    let trace = eval_backward(net, &out_bits)?;
    decode_words(net, &trace.input_bits)
}

#[doc = "Verify bit-exact forward and backward parity between `adiabatic` and `Netlist::eval` on `vectors`."]
pub fn verify_against_netlist(
    adiabatic: &AdiabaticNetlist,
    net: &Netlist,
    vectors: &[Vec<u32>],
) -> Result<(), AdiabaticError> {
    let mut vals = Vec::new();
    for x in vectors {
        let got_fwd = eval_forward_words(adiabatic, x)?;
        net.graph.eval_into(|v, i| (x[v] >> i) & 1 == 1, &mut vals);
        let want_mid = net.words(&net.mid, &vals);
        if got_fwd != want_mid {
            return Err(AdiabaticError::ParityMismatch {
                message: format!(
                    "{x:?}: adiabatic forward {got_fwd:?} != netlist mid {want_mid:?}"
                ),
            });
        }
        if adiabatic.zero_garbage {
            let got_back = eval_backward_words(adiabatic, &got_fwd)?;
            let want_end = net.words(&net.end, &vals);
            if got_back != *x || got_back != want_end {
                return Err(AdiabaticError::ParityMismatch {
                    message: format!(
                        "{x:?}: adiabatic backward {got_back:?} != expected {want_end:?}"
                    ),
                });
            }
        }
    }
    Ok(())
}

#[doc = "Verify bit-exact forward and backward parity between `adiabatic` and the R-MIR interpreter on `vectors`."]
pub fn verify_against_module(
    adiabatic: &AdiabaticNetlist,
    m: &Module,
    vectors: &[Vec<u32>],
) -> Result<(), AdiabaticError> {
    let c = checked(m).map_err(|message| AdiabaticError::LoweringFailed { message })?;
    let mask = adiabatic.mask();
    for x in vectors {
        let got_fwd = eval_forward_words(adiabatic, x)?;
        let want_fwd: Vec<u32> = interpret(&c, Dir::Forward, x)
            .map_err(|message| AdiabaticError::ParityMismatch { message })?
            .into_iter()
            .map(|w| w & mask)
            .collect();
        if got_fwd != want_fwd {
            return Err(AdiabaticError::ParityMismatch {
                message: format!("{x:?}: adiabatic forward {got_fwd:?} != R-MIR {want_fwd:?}"),
            });
        }
        if adiabatic.zero_garbage {
            let got_back = eval_backward_words(adiabatic, &got_fwd)?;
            let want_back: Vec<u32> = interpret(&c, Dir::Backward, &want_fwd)
                .map_err(|message| AdiabaticError::ParityMismatch { message })?
                .into_iter()
                .map(|w| w & mask)
                .collect();
            if got_back != *x || got_back != want_back {
                return Err(AdiabaticError::ParityMismatch {
                    message: format!(
                        "{x:?}: adiabatic backward {got_back:?} != R-MIR backward {want_back:?}"
                    ),
                });
            }
        }
    }
    Ok(())
}
