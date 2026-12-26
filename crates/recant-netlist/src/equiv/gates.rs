//! Reversible primitive execution and scheduling on logical wires.

use crate::adiabatic::AdiabaticNetlist;
use crate::adiabatic_sim::{decode_words, encode_words};
use crate::optical::{RevCircuit, RevGate};

/// Earliest layer with disjoint operands, including controls.
pub(crate) fn logical_depth(circuit: &RevCircuit) -> usize {
    let mut levels = vec![0; circuit.total_bits];
    for &gate in &circuit.gates {
        let wires: &[_] = match gate {
            RevGate::Not { target } | RevGate::OeoAbsorb { target } => &[target],
            RevGate::Swap { a, b } => &[a, b],
            RevGate::Cnot { control, target } => &[control, target],
            RevGate::Toffoli {
                control1,
                control2,
                target,
            } => &[control1, control2, target],
            RevGate::Fredkin { control, a, b } => &[control, a, b],
        };
        let depth = wires.iter().map(|&i| levels[i]).max().unwrap_or(0) + 1;
        for &i in wires {
            levels[i] = depth;
        }
    }
    levels.into_iter().max().unwrap_or(0)
}

fn apply(bits: &mut [bool], gate: RevGate) -> Result<(), String> {
    match gate {
        RevGate::Not { target } => bits[target] ^= true,
        RevGate::Swap { a, b } => bits.swap(a, b),
        RevGate::Cnot { control, target } => bits[target] ^= bits[control],
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => {
            bits[target] ^= bits[control1] && bits[control2];
        }
        RevGate::Fredkin { control, a, b } => {
            if bits[control] {
                bits.swap(a, b);
            }
        }
        RevGate::OeoAbsorb { .. } => return Err("absorption has no inverse".into()),
    }
    Ok(())
}

/// The two CMOS lowerings already checked operand ranges and aliasing.
/// Use their store codec so all simulations agree on the bit order.
pub(super) fn run(
    circuit: &RevCircuit,
    layout: &AdiabaticNetlist,
    input: &[u32],
) -> Result<(Vec<u32>, Vec<u32>), String> {
    let mut bits = encode_words(layout, input).map_err(|e| e.to_string())?;
    let read = |bits: &[bool]| {
        let (store, scratch) = bits.split_at(circuit.store_bits());
        if scratch.contains(&true) {
            return Err("nonzero reversible scratch output".into());
        }
        decode_words(layout, store).map_err(|e| e.to_string())
    };
    bits.resize(circuit.total_bits, false);
    for &gate in &circuit.gates {
        apply(&mut bits, gate)?;
    }
    let forward = read(&bits)?;
    for &gate in circuit.gates.iter().rev() {
        apply(&mut bits, gate)?;
    }
    Ok((forward, read(&bits)?))
}
