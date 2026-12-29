//! Steepest-descent shear orbit search on sparse rank-48, candidate generator, and Pareto frontiers.

use crate::constructions::{polynomial, power, schoolbook, strassen, winograd};
use crate::linear::{Tile, compose};
use crate::rank48::{ACCURATE, HalfPlane, HalfTerms, SPARSE, coefficients, half_units};
use crate::short_schedule::short_schedule;

/// Apply a single row or column shear to a `48 x 16` half-unit plane.
///
/// Returns `None` if any updated coefficient leaves `{0, ±1, ±2, ±4}` (half-units for `0, ±1/2, ±1, ±2`).
#[must_use]
pub fn shear(
    plane: &HalfPlane,
    target: usize,
    source: usize,
    sign: i8,
    stride: usize,
) -> Option<HalfPlane> {
    let start = stride * target;
    let offset = (stride as isize) * (source as isize - target as isize);
    let mut indices = [0usize; 4];
    if stride == 4 {
        for (k, slot) in indices.iter_mut().enumerate() {
            *slot = start + k;
        }
    } else {
        for (k, slot) in indices.iter_mut().enumerate() {
            *slot = start + 4 * k;
        }
    }
    let mut result = *plane;
    for (r, row) in plane.iter().enumerate() {
        for &i in &indices {
            let src_idx = (i as isize + offset) as usize;
            let next = i16::from(row[i]) + i16::from(sign) * i16::from(row[src_idx]);
            if !matches!(next.abs(), 0 | 1 | 2 | 4) {
                return None;
            }
            result[r][i] = next as i8;
        }
    }
    Some(result)
}

/// Enumerate all valid paired inverse-transpose shear neighbors of `terms` in canonical Python order.
#[must_use]
pub fn neighbors(terms: &HalfTerms) -> Vec<HalfTerms> {
    const AXES: [(usize, usize, usize, usize); 3] = [(0, 1, 1, 4), (0, 4, 2, 4), (1, 1, 2, 1)];
    let mut out = Vec::new();
    for &(left, a, right, b) in &AXES {
        for i in 0..4 {
            for j in 0..4 {
                if i == j {
                    continue;
                }
                for sign in [-1i8, 1i8] {
                    if let (Some(l_plane), Some(r_plane)) = (
                        shear(&terms[left], i, j, sign, a),
                        shear(&terms[right], j, i, -sign, b),
                    ) {
                        let mut cand = *terms;
                        cand[left] = l_plane;
                        cand[right] = r_plane;
                        out.push(cand);
                    }
                }
            }
        }
    }
    out
}

/// Lexicographic descent objective `(frobenius_squared_half_units, unit_box_bound, support_nnz)`.
#[must_use]
pub fn score(terms: &HalfTerms) -> (u128, u128, usize) {
    let [u, v, w] = terms;
    let mut mass = [0u128; 48];
    for r in 0..48 {
        let su: u128 = u[r].iter().map(|&c| u128::from(c.unsigned_abs())).sum();
        let sv: u128 = v[r].iter().map(|&c| u128::from(c.unsigned_abs())).sum();
        mass[r] = su * sv;
    }
    let mut col_sums = [0u128; 16];
    for (row, &m) in w.iter().zip(&mass) {
        for (sum, &val) in col_sums.iter_mut().zip(row) {
            *sum += u128::from(val.unsigned_abs()) * m;
        }
    }
    let bound = col_sums.into_iter().max().unwrap_or(0);
    let mut squares = 1u128;
    for plane in terms {
        let mut s = 0u128;
        for row in plane {
            for &c in row {
                let x = u128::from(c.unsigned_abs());
                s += x * x;
            }
        }
        squares *= s;
    }
    let nnz = terms
        .iter()
        .flat_map(|p| p.iter())
        .flat_map(|r| r.iter())
        .filter(|&&c| c != 0)
        .count();
    (squares, bound, nnz)
}

/// Steepest descent over paired inverse-transpose shears preserving strict first-minimum tie breaking.
#[must_use]
pub fn descend(mut terms: HalfTerms) -> HalfTerms {
    loop {
        let cur_score = score(&terms);
        let mut best_terms = terms;
        let mut best_score = cur_score;
        let mut improved = false;
        for cand in neighbors(&terms) {
            let s = score(&cand);
            if s < best_score {
                best_score = s;
                best_terms = cand;
                improved = true;
            }
        }
        if !improved {
            return terms;
        }
        terms = best_terms;
    }
}

/// Generate all candidate bilinear tile schemes for `n = 4` (`11` schemes) or `n = 8` (`17` schemes).
pub fn candidates(n: usize) -> Result<Vec<(String, Tile)>, String> {
    if n != 4 && n != 8 {
        return Err("select a 4 or 8 tile".to_string());
    }
    let levels = (usize::BITS - n.leading_zeros() - 1) as usize;
    let mut out = Vec::with_capacity(if n == 4 { 11 } else { 17 });
    out.push(("schoolbook".to_string(), schoolbook(n)));

    let strassen_tile = strassen();
    let winograd_tile = winograd();
    for (name, base) in [("Strassen", &strassen_tile), ("Winograd", &winograd_tile)] {
        out.push((name.to_string(), power(base, levels)?));
        for depth in 1..levels {
            out.push((
                format!("{name}^{depth} x schoolbook"),
                compose(&power(base, depth)?, &schoolbook(n >> depth))?,
            ));
        }
    }

    let poly = polynomial();
    out.push(("polynomial".to_string(), power(&poly, levels)?));
    out.push((
        "Strassen x polynomial".to_string(),
        compose(&power(&strassen_tile, levels - 1)?, &poly)?,
    ));

    let sparse = coefficients(SPARSE);
    let bases = [
        ("accurate", half_units(&coefficients(ACCURATE))),
        ("sparse", half_units(&sparse)),
        ("shear", half_units(&descend(sparse))),
        ("short", short_schedule()),
    ];
    for (label, base) in bases {
        if n == 4 {
            out.push((label.to_string(), base));
        } else {
            out.push((
                format!("{label} x Strassen"),
                compose(&base, &strassen_tile)?,
            ));
            out.push((
                format!("{label} x Winograd"),
                compose(&base, &winograd_tile)?,
            ));
        }
    }
    Ok(out)
}

/// Non-dominated Pareto frontier for minimization over integer pairs `(a, b)`.
#[must_use]
pub fn frontier_u64(costs: &[(u64, u64)]) -> Vec<bool> {
    costs
        .iter()
        .map(|&point| {
            !costs
                .iter()
                .any(|&other| other != point && other.0 <= point.0 && other.1 <= point.1)
        })
        .collect()
}

/// Non-dominated Pareto frontier for minimization over `(rank, negated_min_snr_db)` pairs.
#[must_use]
pub fn frontier_rank_f64(costs: &[(usize, f64)]) -> Vec<bool> {
    costs
        .iter()
        .map(|&point| {
            !costs
                .iter()
                .any(|&other| other != point && other.0 <= point.0 && other.1 <= point.1)
        })
        .collect()
}
