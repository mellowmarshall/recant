//! Exact rational verification and algebraic complexity metrics over all `n^6` bilinear entries.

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
    let m = tile.n * tile.n;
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
            .rows()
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

/// Compute all `n^2` residual blocks (each of length `n^4`, total `n^6` bilinear entries).
pub fn residual_blocks(tile: &Tile) -> Result<Vec<Vec<Dyadic>>, String> {
    let [u, v, w] = exact_rows(tile)?;
    let n = tile.n;
    let m = n * n;
    let products: Vec<Vec<(usize, Dyadic)>> = u
        .iter()
        .zip(&v)
        .map(|(left, right)| {
            let mut prod = Vec::with_capacity(left.len() * right.len());
            for (&i, &x) in left {
                for (&j, &y) in right {
                    prod.push((i * m + j, x * y));
                }
            }
            prod
        })
        .collect();

    let mut blocks = Vec::with_capacity(m);
    for (out, weights) in w.iter().enumerate() {
        let mut actual = vec![Dyadic::ZERO; m * m];
        for (&r, &scale) in weights {
            for &(index, value) in &products[r] {
                actual[index] = actual[index] + (scale * value);
            }
        }
        let p = out / n;
        let q = out % n;
        for j in 0..n {
            let idx = (p * n + j) * m + j * n + q;
            actual[idx] = actual[idx] - Dyadic::ONE;
        }
        blocks.push(actual);
    }
    Ok(blocks)
}

/// Prove exact bilinear equivalence over all `n^6` entries, returning `(entries_checked, max_abs_residual)`.
pub fn prove(tile: &Tile) -> Result<(usize, Dyadic), String> {
    let m = tile.n * tile.n;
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
    let total_shift = su + sv + sw;

    let raw_u = tile.u.rows();
    let raw_v = tile.v.rows();
    let raw_w = tile.w.rows();

    let max_coeff = raw_u
        .iter()
        .chain(&raw_v)
        .chain(&raw_w)
        .flat_map(|row| row.values())
        .map(|v| v.unsigned_abs())
        .max()
        .unwrap_or(0);

    let n = tile.n;
    let checked = m * m * m;

    if total_shift <= 32 && max_coeff <= (1u128 << 20) {
        let products: Vec<Vec<(usize, i128)>> = raw_u
            .iter()
            .zip(&raw_v)
            .map(|(left, right)| {
                let mut prod = Vec::with_capacity(left.len() * right.len());
                for (&i, &x) in left {
                    for (&j, &y) in right {
                        prod.push((i * m + j, x * y));
                    }
                }
                prod
            })
            .collect();
        let unit = 1i128 << total_shift;
        let mut actual = vec![0i128; m * m];
        let mut max_raw: u128 = 0;
        for (out, weights) in raw_w.iter().enumerate() {
            actual.fill(0);
            for (&r, &scale) in weights {
                for &(index, value) in &products[r] {
                    actual[index] += scale * value;
                }
            }
            let p = out / n;
            let q = out % n;
            for j in 0..n {
                actual[(p * n + j) * m + j * n + q] -= unit;
            }
            for &val in &actual {
                max_raw = max_raw.max(val.unsigned_abs());
            }
        }
        return Ok((checked, Dyadic::new(I256::from_u128(max_raw), total_shift)));
    }

    let blocks = residual_blocks(tile)?;
    let mut largest = Dyadic::ZERO;
    for block in &blocks {
        for &val in block {
            let a = val.abs();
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
                max_num_bits = max_num_bits.max(val.numerator().abs().bit_length());
                max_den = max_den.max(val.denominator_u128());
            }
        }
    }

    let plane_sq = |plane: &DyadicPlane| -> Dyadic {
        let mut acc = Dyadic::ZERO;
        for row in plane {
            for &x in row.values() {
                acc = acc + (x * x);
            }
        }
        acc
    };
    let squares = plane_sq(&u) * plane_sq(&v) * plane_sq(&w);

    let weights: Vec<Dyadic> = u
        .iter()
        .zip(&v)
        .map(|(a, b)| {
            let sa = a.values().fold(Dyadic::ZERO, |acc, &x| acc + x.abs());
            let sb = b.values().fold(Dyadic::ZERO, |acc, &x| acc + x.abs());
            sa * sb
        })
        .collect();

    let mut amplification = Dyadic::ZERO;
    let mut max_abs_w = Dyadic::ZERO;
    for row in &w {
        let mut row_amp = Dyadic::ZERO;
        for (&r, &x) in row {
            let ax = x.abs();
            if ax > max_abs_w {
                max_abs_w = ax;
            }
            row_amp = row_amp + (ax * weights[r]);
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
