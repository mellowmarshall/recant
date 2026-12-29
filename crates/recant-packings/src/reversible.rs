//! Bit-sliced Cuccaro MAJ/UMA reversible circuit simulator and full forward/reverse replay.

use crate::fixed::Layout;
use crate::linear::{Linear, Tap, Tile};
use crate::resource_model::bit_length_i128;
pub use crate::resource_model::{
    CopyProfile, GateCounts, ReplayCounts, WorkspaceCounts, copy_profile, gate_counts, workspace,
};

/// Gate kind for Cuccaro ripple-adder accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RippleKind {
    Adder,
    Multiplier,
}

/// Bit-sliced Cuccaro MAJ/UMA ripple-carry gate sequence for `width` bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CuccaroGate {
    /// CNOT `(control, target)`.
    Cnot(usize, usize),
    /// Toffoli `(control_a, control_b, target)`.
    Toffoli(usize, usize, usize),
}

/// Generate the Cuccaro MAJ/UMA gate sequence for a `width`-bit ripple adder.
#[must_use]
pub fn cuccaro(width: usize) -> Vec<CuccaroGate> {
    let mut gates = Vec::with_capacity(6 * width);
    for i in 0..width {
        let (a, b, c) = (i, width + 1 + i, i + 1);
        gates.push(CuccaroGate::Cnot(c, b));
        gates.push(CuccaroGate::Cnot(c, a));
        gates.push(CuccaroGate::Toffoli(a, b, c));
    }
    for i in (0..width).rev() {
        let (a, b, c) = (i, width + 1 + i, i + 1);
        gates.push(CuccaroGate::Toffoli(a, b, c));
        gates.push(CuccaroGate::Cnot(c, a));
        gates.push(CuccaroGate::Cnot(a, b));
    }
    gates
}

fn pack_batch(values: &[i128], width: usize) -> Vec<u64> {
    let mut planes = vec![0u64; width];
    for (case_idx, &value) in values.iter().enumerate() {
        for (bit, plane) in planes.iter_mut().enumerate() {
            let b = ((value >> bit) & 1) as u64;
            *plane |= b << case_idx;
        }
    }
    planes
}

fn registers_batch(cases: &[Vec<i128>], width: usize) -> Vec<Vec<u64>> {
    if cases.is_empty() {
        return Vec::new();
    }
    let cols = cases[0].len();
    let mut out = Vec::with_capacity(cols);
    let mut col_vals = vec![0i128; cases.len()];
    for c in 0..cols {
        for (r, row) in cases.iter().enumerate() {
            col_vals[r] = row[c];
        }
        out.push(pack_batch(&col_vals, width));
    }
    out
}

fn ripple_in_place(
    src: &[u64],
    dst: &mut [u64],
    subtract: bool,
    scratch: &mut Vec<u64>,
    counts: &mut GateCounts,
    kind: RippleKind,
) -> Result<(), String> {
    let w = src.len();
    debug_assert_eq!(dst.len(), w);
    scratch.clear();
    scratch.reserve(1 + 2 * w);
    scratch.push(0u64);
    scratch.extend_from_slice(src);
    scratch.extend_from_slice(dst);

    if subtract {
        for i in 0..w {
            let (a, b, c) = (i, w + 1 + i, i + 1);
            scratch[b] ^= scratch[a];
            scratch[a] ^= scratch[c];
            scratch[c] ^= scratch[a] & scratch[b];
        }
        for i in (0..w).rev() {
            let (a, b, c) = (i, w + 1 + i, i + 1);
            scratch[c] ^= scratch[a] & scratch[b];
            scratch[a] ^= scratch[c];
            scratch[b] ^= scratch[c];
        }
    } else {
        for i in 0..w {
            let (a, b, c) = (i, w + 1 + i, i + 1);
            scratch[b] ^= scratch[c];
            scratch[a] ^= scratch[c];
            scratch[c] ^= scratch[a] & scratch[b];
        }
        for i in (0..w).rev() {
            let (a, b, c) = (i, w + 1 + i, i + 1);
            scratch[c] ^= scratch[a] & scratch[b];
            scratch[a] ^= scratch[c];
            scratch[b] ^= scratch[a];
        }
    }

    if scratch[0] != 0 || scratch[1..=w] != *src {
        return Err("carry or source not restored".to_string());
    }
    dst.copy_from_slice(&scratch[(w + 1)..]);

    let cnot_delta = (4 * w) as u64;
    let toff_delta = (2 * w) as u64;
    match kind {
        RippleKind::Adder => {
            counts.adder_cnot += cnot_delta;
            counts.adder_toffoli += toff_delta;
        }
        RippleKind::Multiplier => {
            counts.multiplier_cnot += cnot_delta;
            counts.multiplier_toffoli += toff_delta;
        }
    }
    Ok(())
}

/// Sign-extend or truncate a bit-sliced word to `width` bits.
#[must_use]
pub fn extend(word: &[u64], width: usize) -> Vec<u64> {
    if word.len() >= width {
        return word[..width].to_vec();
    }
    let sign = *word.last().unwrap_or(&0);
    let mut out = Vec::with_capacity(width);
    out.extend_from_slice(word);
    out.resize(width, sign);
    out
}

fn fill_shifted(wires: &[Vec<u64>], tap: Tap, width: usize, out: &mut Vec<u64>) {
    out.clear();
    if tap.scale == 0 {
        out.resize(width, 0);
        return;
    }
    let shift = bit_length_i128(tap.scale) - 1;
    out.resize(shift, 0);
    let src = &wires[tap.index];
    let take = width - shift;
    if src.len() >= take {
        out.extend_from_slice(&src[..take]);
    } else {
        let sign = *src.last().unwrap_or(&0);
        out.extend_from_slice(src);
        out.resize(width, sign);
    }
}

/// Read wire `tap` shifted left by `log2(|tap.scale|)` and extended to `width` bits.
#[must_use]
pub fn shifted(wires: &[Vec<u64>], tap: Tap, width: usize) -> Vec<u64> {
    let mut out = Vec::with_capacity(width);
    fill_shifted(wires, tap, width, &mut out);
    out
}

/// Execute (or reverse) a straight-line linear plane on bit-sliced `wires`, updating `counts`.
pub fn linear(
    program: &Linear,
    wires: &mut Vec<Vec<u64>>,
    width: usize,
    counts: &mut GateCounts,
    reverse: bool,
) -> Result<Vec<Vec<u64>>, String> {
    let mut scratch = Vec::with_capacity(1 + 2 * width);
    let mut left = Vec::with_capacity(width);
    let mut right = Vec::with_capacity(width);

    let mut run_gate = |a: Tap, b: Tap, wires: &mut Vec<Vec<u64>>| -> Result<(), String> {
        fill_shifted(wires, a, width, &mut left);
        fill_shifted(wires, b, width, &mut right);
        if a.scale != 0 {
            counts.copy_cnot += (width - bit_length_i128(a.scale) + 1) as u64;
        }
        if b.scale != 0 {
            counts.copy_cnot += (2 * (width - bit_length_i128(b.scale) + 1)) as u64;
        }
        let mut dst = if reverse {
            wires.pop().ok_or("linear wire underflow")?
        } else {
            left.clone()
        };
        ripple_in_place(
            &right,
            &mut dst,
            (b.scale < 0) ^ reverse,
            &mut scratch,
            counts,
            RippleKind::Adder,
        )?;
        if reverse {
            if dst != left {
                return Err("linear workspace not cleared".to_string());
            }
        } else {
            wires.push(dst);
        }
        Ok(())
    };

    if reverse {
        for &(a, b) in program.gates.iter().rev() {
            run_gate(a, b, wires)?;
        }
        Ok(Vec::new())
    } else {
        for &(a, b) in &program.gates {
            run_gate(a, b, wires)?;
        }
        Ok(program
            .outputs
            .iter()
            .map(|&t| shifted(wires, t, width))
            .collect())
    }
}

/// Execute (or uncompute when `undo` is `Some`) a bit-sliced signed partial-product multiplier.
pub fn multiplier(
    x: &[u64],
    y: &[u64],
    counts: &mut GateCounts,
    undo: Option<Vec<u64>>,
) -> Result<Vec<u64>, String> {
    let width = x.len() + y.len();
    let is_undo = undo.is_some();
    let mut result = undo.unwrap_or_else(|| vec![0u64; width]);
    let mut scratch = Vec::with_capacity(1 + 2 * width);
    let mut row = Vec::with_capacity(width);
    let x_sign = *x.last().unwrap_or(&0);

    let mut run_step = |i: usize, result: &mut [u64]| -> Result<(), String> {
        let len = width - i;
        let yi = y[i];
        row.clear();
        let copy_len = x.len().min(len);
        for &bit in &x[..copy_len] {
            row.push(bit & yi);
        }
        if len > copy_len {
            row.resize(len, x_sign & yi);
        }
        counts.multiplier_toffoli += (2 * len) as u64;
        let minus = (i == y.len() - 1) ^ is_undo;
        ripple_in_place(
            &row,
            &mut result[i..],
            minus,
            &mut scratch,
            counts,
            RippleKind::Multiplier,
        )
    };

    if is_undo {
        for i in (0..y.len()).rev() {
            run_step(i, &mut result)?;
        }
        if result.iter().any(|&w| w != 0) {
            return Err("product not cleared".to_string());
        }
    } else {
        for i in 0..y.len() {
            run_step(i, &mut result)?;
        }
    }
    Ok(result)
}

fn replay_batch(
    tile: &Tile,
    bits: usize,
    widths: Layout,
    left_cases: &[Vec<i128>],
    right_cases: &[Vec<i128>],
    expected_cases: &[Vec<i128>],
) -> Result<GateCounts, String> {
    let mut counts = GateCounts::default();
    let mut left = registers_batch(left_cases, bits);
    let mut right = registers_batch(right_cases, bits);
    let x = linear(&tile.u, &mut left, widths.left, &mut counts, false)?;
    let y = linear(&tile.v, &mut right, widths.right, &mut counts, false)?;
    let mut products = Vec::with_capacity(x.len());
    for (a, b) in x.iter().zip(&y) {
        products.push(multiplier(a, b, &mut counts, None)?);
    }
    let outputs = linear(
        &tile.w,
        &mut products,
        widths.accumulator,
        &mut counts,
        false,
    )?;
    let denom: u128 = tile.planes().iter().map(|p| p.denominator).product();
    let shift = denom.trailing_zeros() as usize;
    let out_width = 2 * bits + (usize::BITS - tile.n.leading_zeros() - 1) as usize;
    let copied: Vec<Vec<u64>> = outputs
        .iter()
        .map(|word| word[shift..(shift + out_width)].to_vec())
        .collect();
    counts.copy_cnot += (out_width * outputs.len()) as u64;
    let expected_regs = registers_batch(expected_cases, out_width);
    let low_dirty = outputs
        .iter()
        .any(|word| word[..shift].iter().any(|&b| b != 0));
    if copied != expected_regs || low_dirty {
        return Err("bit-sliced product mismatch".to_string());
    }
    linear(
        &tile.w,
        &mut products,
        widths.accumulator,
        &mut counts,
        true,
    )?;
    for ((a, b), p) in x.iter().zip(&y).zip(products) {
        multiplier(a, b, &mut counts, Some(p))?;
    }
    linear(&tile.v, &mut right, widths.right, &mut counts, true)?;
    linear(&tile.u, &mut left, widths.left, &mut counts, true)?;
    counts.total_cnot = counts.copy_cnot + counts.multiplier_cnot + counts.adder_cnot;
    counts.total_toffoli = counts.multiplier_toffoli + counts.adder_toffoli;
    Ok(counts)
}

/// Replay `tile` bit-sliced forward and reverse on all `(a, b)` cases, verifying zero garbage
/// and exact bit-level agreement with `expected`.
pub fn replay(
    tile: &Tile,
    bits: usize,
    widths: Layout,
    cases: &[(Vec<i128>, Vec<i128>)],
    expected: &[Vec<i128>],
) -> Result<ReplayCounts, String> {
    if cases.len() != expected.len() {
        return Err("case and expected lengths differ".to_string());
    }
    let mut final_gates: Option<GateCounts> = None;
    let mut start = 0usize;
    while start < cases.len() {
        let end = (start + 64).min(cases.len());
        let left_batch: Vec<Vec<i128>> = cases[start..end].iter().map(|(a, _)| a.clone()).collect();
        let right_batch: Vec<Vec<i128>> =
            cases[start..end].iter().map(|(_, b)| b.clone()).collect();
        let gates = replay_batch(
            tile,
            bits,
            widths,
            &left_batch,
            &right_batch,
            &expected[start..end],
        )?;
        if let Some(prev) = final_gates {
            if prev != gates {
                return Err("inconsistent batch gate counts".to_string());
            }
        } else {
            final_gates = Some(gates);
        }
        start = end;
    }
    let gates = final_gates.unwrap_or_else(|| {
        let profiles = [
            copy_profile(&tile.u),
            copy_profile(&tile.v),
            copy_profile(&tile.w),
        ];
        gate_counts(tile, bits, widths, &profiles)
    });
    Ok(ReplayCounts {
        gates,
        workspace: workspace(tile, bits, widths),
    })
}
