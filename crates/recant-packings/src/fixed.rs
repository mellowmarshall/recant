//! Exact interval-bounded guarded widths, wrapping Q1.(b-1) evaluation, and full-scale fixed-point replay.

use serde::{Deserialize, Serialize};

use crate::dyadic::I256;
use crate::linear::{Linear, SparseRow, Tile};
use crate::reversible::{ReplayCounts, replay};

/// Guarded uniform register widths for a bilinear tile's three planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// Uniform bit width of left linear plane `U`.
    pub left: usize,
    /// Uniform bit width of right linear plane `V`.
    pub right: usize,
    /// Uniform bit width of accumulator/decoding plane `W`.
    pub accumulator: usize,
}

/// Minimum signed two's-complement bit width needed for `x`.
#[must_use]
pub fn signed_bits(x: I256) -> usize {
    x.signed_bits()
}

/// Propagate exact integer interval bounds through an expanded linear plane `(wires, outputs)`,
/// failing closed on `I256` overflow.
pub fn checked_bounds(
    forms: &(Vec<SparseRow>, Vec<SparseRow>),
    inputs: &[(I256, I256)],
) -> Result<(Vec<(I256, I256)>, usize), String> {
    let interval = |row: &SparseRow| -> Result<(I256, I256), String> {
        let mut lo = I256::ZERO;
        let mut hi = I256::ZERO;
        for (&index, &scale) in row {
            let (a, b) = inputs[index];
            let s = I256::from_i128(scale);
            let (t_lo, t_hi) = if scale > 0 {
                (
                    s.checked_mul(a).ok_or("interval bound mul overflow")?,
                    s.checked_mul(b).ok_or("interval bound mul overflow")?,
                )
            } else {
                (
                    s.checked_mul(b).ok_or("interval bound mul overflow")?,
                    s.checked_mul(a).ok_or("interval bound mul overflow")?,
                )
            };
            lo = lo.checked_add(t_lo).ok_or("interval bound add overflow")?;
            hi = hi.checked_add(t_hi).ok_or("interval bound add overflow")?;
        }
        Ok((lo, hi))
    };

    let (temporary, result) = forms;
    let mut width = 1usize;
    for row in temporary {
        let (lo, hi) = interval(row)?;
        width = width.max(signed_bits(lo)).max(signed_bits(hi));
    }
    let mut outputs = Vec::with_capacity(result.len());
    for row in result {
        let pair = interval(row)?;
        width = width.max(signed_bits(pair.0)).max(signed_bits(pair.1));
        outputs.push(pair);
    }
    Ok((outputs, width))
}

/// Propagate exact integer interval bounds through an expanded linear plane `(wires, outputs)`.
#[must_use]
pub fn bounds(
    forms: &(Vec<SparseRow>, Vec<SparseRow>),
    inputs: &[(I256, I256)],
) -> (Vec<(I256, I256)>, usize) {
    checked_bounds(forms, inputs).expect("interval bounds fit in I256")
}

/// Compute exact overflow-free uniform widths `(left, right, accumulator)` fail-closed.
pub fn checked_layout(
    tile: &Tile,
    bits: usize,
    forms: Option<&[(Vec<SparseRow>, Vec<SparseRow>); 3]>,
) -> Result<Layout, String> {
    if bits == 0 || bits >= 256 {
        return Err(format!("invalid input width {bits}"));
    }
    let owned;
    let expanded = match forms {
        Some(f) => f,
        None => {
            owned = [
                tile.u.checked_expanded()?,
                tile.v.checked_expanded()?,
                tile.w.checked_expanded()?,
            ];
            &owned
        }
    };
    let half = I256::checked_pow2((bits - 1) as u32).ok_or("input width exceeds I256")?;
    let low = half.checked_neg().ok_or("input bound neg overflow")?;
    let high = half
        .checked_sub(I256::ONE)
        .ok_or("input bound sub overflow")?;
    let inputs = vec![(low, high); tile.n * tile.n];

    let (a, left) = checked_bounds(&expanded[0], &inputs)?;
    let (b, right) = checked_bounds(&expanded[1], &inputs)?;

    let mut products = Vec::with_capacity(a.len());
    for (&(al, ah), &(bl, bh)) in a.iter().zip(&b) {
        let c0 = al.checked_mul(bl).ok_or("product bound overflow")?;
        let c1 = al.checked_mul(bh).ok_or("product bound overflow")?;
        let c2 = ah.checked_mul(bl).ok_or("product bound overflow")?;
        let c3 = ah.checked_mul(bh).ok_or("product bound overflow")?;
        let p_min = c0.min(c1).min(c2).min(c3);
        let p_max = c0.max(c1).max(c2).max(c3);
        products.push((p_min, p_max));
    }
    let (_, acc) = checked_bounds(&expanded[2], &products)?;
    Ok(Layout {
        left,
        right,
        accumulator: acc,
    })
}

/// Compute exact overflow-free uniform widths `(left, right, accumulator)` for `bits`-bit signed inputs.
#[must_use]
pub fn layout(
    tile: &Tile,
    bits: usize,
    forms: Option<&[(Vec<SparseRow>, Vec<SparseRow>); 3]>,
) -> Layout {
    checked_layout(tile, bits, forms).expect("layout bounds fit in I256")
}

/// Wrap `x` into a signed `width`-bit two's-complement integer (`1 <= width <= 128`).
#[must_use]
pub fn wrap(x: i128, width: usize) -> i128 {
    assert!((1..=128).contains(&width), "invalid wrap width {width}");
    if width == 128 {
        return x;
    }
    let shift = 128 - width;
    (x << shift) >> shift
}

/// Execute a linear plane at signed register width `width`, returning `(outputs, peak_abs)`.
#[must_use]
pub fn execute(plane: &Linear, inputs: &[i128], width: usize) -> (Vec<i128>, u128) {
    let mut wires = Vec::with_capacity(plane.inputs + plane.gates.len());
    wires.extend_from_slice(inputs);
    let mut peak = wires.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    for &(a, b) in &plane.gates {
        let value = wires[a.index] * a.scale + wires[b.index] * b.scale;
        peak = peak.max(value.unsigned_abs());
        wires.push(wrap(value, width));
    }
    let mut outputs = Vec::with_capacity(plane.outputs.len());
    for &t in &plane.outputs {
        let val = wrap(wires[t.index] * t.scale, width);
        peak = peak.max(val.unsigned_abs());
        outputs.push(val);
    }
    (outputs, peak)
}

/// Evaluate an entire tile at the specified `(left, right, accumulator)` widths.
#[must_use]
pub fn evaluate(tile: &Tile, a: &[i128], b: &[i128], widths: Layout) -> (Vec<i128>, u128) {
    let (x, _) = execute(&tile.u, a, widths.left);
    let (y, _) = execute(&tile.v, b, widths.right);
    let prod_width = widths.left + widths.right;
    let terms: Vec<i128> = x
        .iter()
        .zip(&y)
        .map(|(&i, &j)| wrap(i * j, prod_width))
        .collect();
    execute(&tile.w, &terms, widths.accumulator)
}

/// Exact integer `n x n` matrix multiplication.
#[must_use]
pub fn multiply_int(a: &[i128], b: &[i128], n: usize) -> Vec<i128> {
    let mut out = Vec::with_capacity(n * n);
    for i in 0..n {
        for j in 0..n {
            let mut sum = 0i128;
            for k in 0..n {
                sum += a[i * n + k] * b[k * n + j];
            }
            out.push(sum);
        }
    }
    out
}

/// Exact `f64` `n x n` matrix multiplication.
#[must_use]
pub fn multiply_f64(a: &[f64], b: &[f64], n: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(n * n);
    for i in 0..n {
        for j in 0..n {
            let mut sum = 0.0f64;
            for k in 0..n {
                sum += a[i * n + k] * b[k * n + j];
            }
            out.push(sum);
        }
    }
    out
}

/// Four deterministic full-scale Q1.(b-1) stress probes for an `n x n` tile.
#[must_use]
pub fn extremes(n: usize, bits: usize) -> Vec<(Vec<i128>, Vec<i128>)> {
    let low = -(1i128 << (bits - 1));
    let high = !low;
    let size = n * n;
    let alt_lh: Vec<i128> = (0..size)
        .map(|i| if i % 2 == 0 { low } else { high })
        .collect();
    let alt_hl: Vec<i128> = (0..size)
        .map(|i| if i % 2 == 0 { high } else { low })
        .collect();
    let diag: Vec<i128> = (0..size)
        .map(|i| if i % (n + 1) == 0 { high } else { 0 })
        .collect();
    vec![
        (vec![low; size], vec![low; size]),
        (vec![high; size], vec![low; size]),
        (alt_lh, alt_hl.clone()),
        (diag, alt_hl),
    ]
}

/// Fixed-point replay and narrow-wrapping benchmark report for one input bit width.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FixedBench {
    /// Input precision `b` in bits.
    pub input_bits: usize,
    /// Guarded `(left, right)` operand widths in bits.
    pub operand_bits: [usize; 2],
    /// Guarded accumulator width in bits.
    pub accumulator_bits: usize,
    /// Peak observed intermediate or output magnitude across probes and trials.
    pub observed_peak_abs: u128,
    /// Binary-point fraction guard bits (`log2(denom_u * denom_v * denom_w)`).
    pub fraction_guard_bits: usize,
    /// Mismatches under guarded uniform widths (must be `0`).
    pub guarded_mismatches: usize,
    /// Mismatches under narrow `(b, b, 2b)` wrapping arithmetic.
    pub narrow_mismatches: usize,
    /// Total matrix output entries checked across probes and trials.
    pub entries: usize,
    /// Guarded Q1.(b-1) SNR in dB against unquantized targets (trials only).
    pub guarded_snr_db: f64,
    /// Narrow-wrapping SNR in dB against unquantized targets (trials only).
    pub narrow_snr_db: f64,
    /// Effective number of bits lost under narrow wrapping.
    pub narrow_enob_loss: f64,
    /// Reversible gate and workspace counts verified by full bit-sliced replay.
    #[serde(flatten)]
    pub replay: ReplayCounts,
}

/// Run exact guarded vs narrow fixed-point probes + trials and bit-sliced reversible replay.
pub fn fixed_bench(
    tile: &Tile,
    bits: usize,
    cases: &[(Vec<i128>, Vec<i128>)],
    targets: &[Vec<f64>],
) -> Result<FixedBench, String> {
    if cases.len() != targets.len() {
        return Err("fixed_bench cases and targets length mismatch".to_string());
    }
    let widths = checked_layout(tile, bits, None)?;
    let narrow = Layout {
        left: bits,
        right: bits,
        accumulator: bits * 2,
    };
    let denominator: u128 = tile.planes().iter().try_fold(1u128, |acc, p| {
        let d = p.denominator;
        if d == 0 || (d & (d - 1)) != 0 {
            return Err("expected a positive power of two".to_string());
        }
        acc.checked_mul(d)
            .ok_or_else(|| "denominator product overflow".to_string())
    })?;
    let shift = denominator.trailing_zeros() as usize;
    let denom_i128 = i128::try_from(denominator).map_err(|_| "denominator exceeds i128")?;

    let mut peak = 0u128;
    let mut failures = 0usize;
    let mut count = 0usize;
    let mut energy = 0.0f64;
    let mut guarded_error = 0.0f64;
    let mut narrow_error = 0.0f64;
    let scale = (1u128 << (2 * bits - 2)) as f64;

    let stress = extremes(tile.n, bits);
    let stress_len = stress.len();
    let mut inputs = stress;
    inputs.extend(cases.iter().cloned());
    let mut expected = Vec::with_capacity(inputs.len());

    for (idx, (a, b)) in inputs.iter().enumerate() {
        let exact = multiply_int(a, b, tile.n);
        let (guarded, observed) = evaluate(tile, a, b, widths);
        if guarded.len() != exact.len()
            || guarded
                .iter()
                .zip(&exact)
                .any(|(&g, &e)| g != e * denom_i128)
        {
            return Err("guarded fixed-point mismatch".to_string());
        }
        peak = peak.max(observed);
        let (limited, _) = evaluate(tile, a, b, narrow);
        for (&lim, &ex) in limited.iter().zip(&exact) {
            if (lim >> shift) != ex {
                failures += 1;
            }
        }
        count += exact.len();
        if idx >= stress_len {
            let target = &targets[idx - stress_len];
            for ((&ex, &lim), &t) in exact.iter().zip(&limited).zip(target) {
                energy += t * t;
                let g_diff = (ex as f64) / scale - t;
                guarded_error += g_diff * g_diff;
                let n_diff = ((lim >> shift) as f64) / scale - t;
                narrow_error += n_diff * n_diff;
            }
        }
        expected.push(exact);
    }

    let replay_counts = replay(tile, bits, widths, &inputs, &expected)?;
    Ok(FixedBench {
        input_bits: bits,
        operand_bits: [widths.left, widths.right],
        accumulator_bits: widths.accumulator,
        observed_peak_abs: peak,
        fraction_guard_bits: shift,
        guarded_mismatches: 0,
        narrow_mismatches: failures,
        entries: count,
        guarded_snr_db: 10.0 * (energy / guarded_error).log10(),
        narrow_snr_db: 10.0 * (energy / narrow_error).log10(),
        narrow_enob_loss: (narrow_error / guarded_error).log10() / (2.0 * 2.0f64.log10()),
        replay: replay_counts,
    })
}
