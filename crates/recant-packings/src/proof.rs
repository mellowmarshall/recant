//! Exact fail-closed rational verification and algebraic complexity metrics over all `n^6` entries.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::dyadic::{Dyadic, I256};
use crate::linear::Tile;

/// Exact dyadic sparse rows for one plane.
pub type DyadicPlane = Vec<BTreeMap<usize, Dyadic>>;

/// Algebraic metrics for a proved bilinear tile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TileMetrics {
    /// Bilinear rank (number of products).
    pub rank: usize,
    /// Total linear additions/subtractions across `(U, V, W)`.
    pub adds: usize,
    /// Signed bit width of the largest reduced numerator across all plane coefficients.
    pub signed_numerator_bits: usize,
    /// Largest reduced power-of-two denominator across all plane coefficients.
    pub max_denominator: u128,
    /// Largest absolute reduced coefficient in the decoding plane `W`, formatted as an exact rational string.
    pub max_abs_w: String,
    /// Exact product `||U||_F^2 * ||V||_F^2 * ||W||_F^2`, formatted as an exact rational string.
    pub frobenius_product_squared: String,
    /// Floating-point Frobenius product `||U||_F * ||V||_F * ||W||_F`.
    pub frobenius_product: f64,
    /// Worst-case unit-box amplification bound `max_k sum_r |W_{k,r}| ||U_r||_1 ||V_r||_1`.
    pub unit_box_amplification_bound: String,
}

/// Validate plane dimensions and power-of-two denominators, returning exact reduced dyadic rows for `(U, V, W)`.
pub fn exact_rows(tile: &Tile) -> Result<[DyadicPlane; 3], String> {
    let m = tile
        .n
        .checked_mul(tile.n)
        .ok_or("tile dimension overflow")?;
    let rank = tile.rank();
    let specs = [(&tile.u, m, rank), (&tile.v, m, rank), (&tile.w, rank, m)];
    let mut out: Vec<DyadicPlane> = Vec::with_capacity(3);
    for (plane, inputs, outputs) in specs {
        let d = plane.denominator;
        if d == 0 || (d & (d - 1)) != 0 {
            return Err("expected a positive power of two".to_string());
        }
        if plane.inputs != inputs || plane.outputs.len() != outputs {
            return Err("inconsistent dimensions".to_string());
        }
        let shift = d.trailing_zeros();
        let rows = plane
            .checked_rows()?
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|(i, x)| (i, Dyadic::new(I256::from_i128(x), shift)))
                    .collect()
            })
            .collect();
        out.push(rows);
    }
    Ok(out.try_into().expect("three planes"))
}

/// Compute all `n^2` residual blocks (each of length `n^4`, total `n^6` bilinear entries) fail-closed.
pub fn residual_blocks(tile: &Tile) -> Result<Vec<Vec<Dyadic>>, String> {
    let [u, v, w] = exact_rows(tile)?;
    let n = tile.n;
    let m = n * n;
    let mut products: Vec<Vec<(usize, Dyadic)>> = Vec::with_capacity(u.len());
    for (left, right) in u.iter().zip(&v) {
        let mut prod = Vec::with_capacity(left.len() * right.len());
        for (&i, &x) in left {
            for (&j, &y) in right {
                prod.push((i * m + j, x.checked_mul(y)?));
            }
        }
        products.push(prod);
    }

    let mut blocks = Vec::with_capacity(m);
    for (out, weights) in w.iter().enumerate() {
        let mut actual = vec![Dyadic::ZERO; m * m];
        for (&r, &scale) in weights {
            for &(index, value) in &products[r] {
                let term = scale.checked_mul(value)?;
                actual[index] = actual[index].checked_add(term)?;
            }
        }
        let p = out / n;
        let q = out % n;
        for j in 0..n {
            let idx = (p * n + j) * m + j * n + q;
            actual[idx] = actual[idx].checked_sub(Dyadic::ONE)?;
        }
        blocks.push(actual);
    }
    Ok(blocks)
}

fn prove_fast_i128(
    n: usize,
    m: usize,
    total_shift: u32,
    raw_u: &[BTreeMap<usize, i128>],
    raw_v: &[BTreeMap<usize, i128>],
    raw_w: &[BTreeMap<usize, i128>],
) -> Option<Dyadic> {
    let unit = 1i128.checked_shl(total_shift)?;
    let mut products: Vec<Vec<(usize, i128)>> = Vec::with_capacity(raw_u.len());
    for (left, right) in raw_u.iter().zip(raw_v) {
        let mut prod = Vec::with_capacity(left.len() * right.len());
        for (&i, &x) in left {
            for (&j, &y) in right {
                prod.push((i * m + j, x.checked_mul(y)?));
            }
        }
        products.push(prod);
    }
    let mut actual = vec![0i128; m * m];
    let mut max_raw: u128 = 0;
    for (out, weights) in raw_w.iter().enumerate() {
        actual.fill(0);
        for (&r, &scale) in weights {
            for &(index, value) in &products[r] {
                let term = scale.checked_mul(value)?;
                actual[index] = actual[index].checked_add(term)?;
            }
        }
        let p = out / n;
        let q = out % n;
        for j in 0..n {
            let idx = (p * n + j) * m + j * n + q;
            actual[idx] = actual[idx].checked_sub(unit)?;
        }
        for &val in &actual {
            max_raw = max_raw.max(val.unsigned_abs());
        }
    }
    Some(Dyadic::new(I256::from_u128(max_raw), total_shift))
}

/// Prove exact bilinear equivalence over all `n^6` entries, returning `(entries_checked, max_abs_residual)`.
pub fn prove(tile: &Tile) -> Result<(usize, Dyadic), String> {
    let m = tile
        .n
        .checked_mul(tile.n)
        .ok_or("tile dimension overflow")?;
    let rank = tile.rank();
    for (plane, inputs, outputs) in [(&tile.u, m, rank), (&tile.v, m, rank), (&tile.w, rank, m)] {
        let d = plane.denominator;
        if d == 0 || (d & (d - 1)) != 0 {
            return Err("expected a positive power of two".to_string());
        }
        if plane.inputs != inputs || plane.outputs.len() != outputs {
            return Err("inconsistent dimensions".to_string());
        }
    }

    let su = tile.u.denominator.trailing_zeros();
    let sv = tile.v.denominator.trailing_zeros();
    let sw = tile.w.denominator.trailing_zeros();
    let total_shift = su
        .checked_add(sv)
        .and_then(|s| s.checked_add(sw))
        .ok_or("denominator shift overflow")?;

    let raw_u = tile.u.checked_rows()?;
    let raw_v = tile.v.checked_rows()?;
    let raw_w = tile.w.checked_rows()?;

    let max_coeff = raw_u
        .iter()
        .chain(&raw_v)
        .chain(&raw_w)
        .flat_map(|row| row.values())
        .map(|v| v.unsigned_abs())
        .max()
        .unwrap_or(0);

    let checked = m
        .checked_mul(m)
        .and_then(|v| v.checked_mul(m))
        .ok_or("n^6 entry count overflow")?;

    if total_shift <= 32
        && max_coeff <= (1u128 << 20)
        && let Some(largest) = prove_fast_i128(tile.n, m, total_shift, &raw_u, &raw_v, &raw_w)
    {
        return Ok((checked, largest));
    }

    let blocks = residual_blocks(tile)?;
    let mut largest = Dyadic::ZERO;
    for block in &blocks {
        for &val in block {
            let a = val
                .checked_abs()
                .ok_or("exact dyadic residual magnitude overflow")?;
            if a > largest {
                largest = a;
            }
        }
    }
    Ok((checked, largest))
}

/// Compute exact algebraic complexity and amplification metrics for `tile`.
pub fn metrics(tile: &Tile) -> Result<TileMetrics, String> {
    let [u, v, w] = exact_rows(tile)?;
    let mut max_num_bits = 0usize;
    let mut max_den = 1u128;
    for plane in [&u, &v, &w] {
        for row in plane {
            for &val in row.values() {
                let abs_num = val
                    .numerator()
                    .checked_abs()
                    .ok_or("numerator magnitude overflow")?;
                max_num_bits = max_num_bits.max(abs_num.bit_length());
                let den = val
                    .checked_denominator_u128()
                    .ok_or("denominator exceeds u128")?;
                max_den = max_den.max(den);
            }
        }
    }

    let plane_sq = |plane: &DyadicPlane| -> Result<Dyadic, String> {
        let mut acc = Dyadic::ZERO;
        for row in plane {
            for &x in row.values() {
                acc = acc.checked_add(x.checked_mul(x)?)?;
            }
        }
        Ok(acc)
    };
    let squares = plane_sq(&u)?
        .checked_mul(plane_sq(&v)?)?
        .checked_mul(plane_sq(&w)?)?;

    let mut weights = Vec::with_capacity(u.len());
    for (a, b) in u.iter().zip(&v) {
        let mut sa = Dyadic::ZERO;
        for &x in a.values() {
            let ax = x.checked_abs().ok_or("u coefficient magnitude overflow")?;
            sa = sa.checked_add(ax)?;
        }
        let mut sb = Dyadic::ZERO;
        for &x in b.values() {
            let ax = x.checked_abs().ok_or("v coefficient magnitude overflow")?;
            sb = sb.checked_add(ax)?;
        }
        weights.push(sa.checked_mul(sb)?);
    }

    let mut amplification = Dyadic::ZERO;
    let mut max_abs_w = Dyadic::ZERO;
    for row in &w {
        let mut row_amp = Dyadic::ZERO;
        for (&r, &x) in row {
            let ax = x.checked_abs().ok_or("w coefficient magnitude overflow")?;
            if ax > max_abs_w {
                max_abs_w = ax;
            }
            row_amp = row_amp.checked_add(ax.checked_mul(weights[r])?)?;
        }
        if row_amp > amplification {
            amplification = row_amp;
        }
    }

    Ok(TileMetrics {
        rank: tile.rank(),
        adds: tile.planes().iter().map(|p| p.gates.len()).sum(),
        signed_numerator_bits: 1 + max_num_bits,
        max_denominator: max_den,
        max_abs_w: max_abs_w.to_string(),
        frobenius_product_squared: squares.to_string(),
        frobenius_product: squares.to_f64().sqrt(),
        unit_box_amplification_bound: amplification.to_string(),
    })
}
