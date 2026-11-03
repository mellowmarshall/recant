//! Non-negative least squares: min ‖A x − b‖ subject to x ≥ 0, by the
//! active-set method of Lawson and Hanson ("Solving Least Squares
//! Problems", 1974, chapter 23, algorithm NNLS), with each unconstrained
//! subproblem solved by Householder QR. For the small dense systems of
//! the energy model ([`crate::model`]): tens of rows, about ten columns.

/// Gradient entries at most this are taken as zero (the model's columns
/// are scaled to unit length and its right side is all ones).
const TOL: f64 = 1e-10;

/// The least-squares solution of `a` (rows) restricted to the columns
/// `cols`, against `b`: the values of those columns, in order. An error
/// if the columns are dependent or fewer rows than columns.
// index loops: the textbook form of the reflections, row by column
#[allow(clippy::needless_range_loop)]
fn least_squares(a: &[Vec<f64>], b: &[f64], cols: &[usize]) -> Result<Vec<f64>, String> {
    let (m, k) = (a.len(), cols.len());
    if m < k {
        return Err(format!("{m} equations for {k} unknowns"));
    }
    let mut r: Vec<Vec<f64>> = a
        .iter()
        .map(|row| cols.iter().map(|&c| row[c]).collect())
        .collect();
    let mut y = b.to_vec();
    for j in 0..k {
        // the Householder reflection that zeros column j below row j
        let norm = (j..m).map(|i| r[i][j] * r[i][j]).sum::<f64>().sqrt();
        if norm == 0.0 {
            return Err(format!("column {} is dependent", cols[j]));
        }
        let alpha = if r[j][j] > 0.0 { -norm } else { norm };
        let mut v: Vec<f64> = (j..m).map(|i| r[i][j]).collect();
        v[0] -= alpha;
        let vv: f64 = v.iter().map(|x| x * x).sum();
        // H = I − 2 v vᵀ / (vᵀ v), applied to columns j.. of R and to y
        let f = |dot: f64| 2.0 * dot / vv;
        for c in j..k {
            let g = f((j..m).map(|i| v[i - j] * r[i][c]).sum());
            for i in j..m {
                r[i][c] -= g * v[i - j];
            }
        }
        let g = f((j..m).map(|i| v[i - j] * y[i]).sum());
        for i in j..m {
            y[i] -= g * v[i - j];
        }
    }
    let mut x = vec![0.0; k];
    for j in (0..k).rev() {
        let s: f64 = (j + 1..k).map(|c| r[j][c] * x[c]).sum();
        if r[j][j].abs() < TOL {
            return Err(format!("column {} is dependent", cols[j]));
        }
        x[j] = (y[j] - s) / r[j][j];
    }
    Ok(x)
}

/// The x ≥ 0 that minimizes ‖A x − b‖, for `a` given as rows.
pub fn solve(a: &[Vec<f64>], b: &[f64]) -> Result<Vec<f64>, String> {
    let n = a.first().map_or(0, Vec::len);
    let mut x = vec![0.0; n];
    let mut passive = vec![false; n];
    // each outer step adds a column and each inner step drops at least
    // one; Lawson and Hanson prove the method finite, but this cap is a
    // choice, not their bound: a run that needs more steps is an error
    for _ in 0..3 * n + 3 {
        let residual: Vec<f64> = a
            .iter()
            .zip(b)
            .map(|(row, bi)| bi - row.iter().zip(&x).map(|(r, x)| r * x).sum::<f64>())
            .collect();
        let gradient: Vec<f64> = (0..n)
            .map(|j| a.iter().zip(&residual).map(|(row, r)| row[j] * r).sum())
            .collect();
        let Some(j) = (0..n)
            .filter(|&j| !passive[j] && gradient[j] > TOL)
            .max_by(|&p, &q| gradient[p].total_cmp(&gradient[q]))
        else {
            return Ok(x);
        };
        passive[j] = true;
        for step in 0.. {
            if step > n {
                return Err("non-negative least squares did not converge".into());
            }
            let cols: Vec<usize> = (0..n).filter(|&c| passive[c]).collect();
            let z = least_squares(a, b, &cols)?;
            if z.iter().all(|&v| v > 0.0) {
                x = vec![0.0; n];
                for (&c, &v) in cols.iter().zip(&z) {
                    x[c] = v;
                }
                break;
            }
            // step from x toward z as far as x stays non-negative, and
            // drop the columns that reach 0
            // (a column with x = z = 0 limits nothing; it is dropped)
            let alpha = cols
                .iter()
                .zip(&z)
                .filter(|&(&c, &v)| v <= 0.0 && x[c] - v > 0.0)
                .map(|(&c, &v)| x[c] / (x[c] - v))
                .fold(f64::INFINITY, f64::min);
            let alpha = if alpha.is_finite() { alpha } else { 0.0 };
            for (&c, &v) in cols.iter().zip(&z) {
                x[c] += alpha * (v - x[c]);
                if x[c] <= TOL {
                    x[c] = 0.0;
                    passive[c] = false;
                }
            }
        }
    }
    Err("non-negative least squares did not converge".into())
}

#[cfg(test)]
mod tests {
    use super::solve;

    #[test]
    fn unconstrained_optimum_when_it_is_non_negative() {
        // x + y = 3, x − y = 1, 2x = 4: the exact solution (2, 1)
        let a = vec![vec![1.0, 1.0], vec![1.0, -1.0], vec![2.0, 0.0]];
        let x = solve(&a, &[3.0, 1.0, 4.0]).unwrap();
        assert!(
            (x[0] - 2.0).abs() < 1e-12 && (x[1] - 1.0).abs() < 1e-12,
            "{x:?}"
        );
    }

    #[test]
    fn negative_optimum_is_clamped() {
        // minimize (x + y − 1)² + (x − 2)² + (y + 1)²: the unconstrained
        // optimum (x, y) = (2, −1) is exact; with y ≥ 0 the optimum is
        // y = 0 and x = 1.5, the mean of 1 and 2 (worked by hand:
        // d/dx [(x − 1)² + (x − 2)²] = 0)
        let a = vec![vec![1.0, 1.0], vec![1.0, 0.0], vec![0.0, 1.0]];
        let x = solve(&a, &[1.0, 2.0, -1.0]).unwrap();
        assert!((x[0] - 1.5).abs() < 1e-12 && x[1] == 0.0, "{x:?}");
    }
}
