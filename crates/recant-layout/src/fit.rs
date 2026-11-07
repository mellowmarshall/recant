//! Non-negative least squares (cyclic coordinate descent on the normal
//! equations, columns scaled to unit norm), for the extraction fit.

/// The `x ≥ 0` minimising `‖A x − b‖²`, `A` given by rows.
pub fn nnls(rows: &[Vec<f64>], b: &[f64]) -> Vec<f64> {
    let n = rows.first().map_or(0, Vec::len);
    let norm: Vec<f64> = (0..n)
        .map(|j| rows.iter().map(|r| r[j] * r[j]).sum::<f64>().sqrt())
        .collect();
    // normal equations of the scaled problem
    let col = |r: &Vec<f64>, j: usize| if norm[j] > 0.0 { r[j] / norm[j] } else { 0.0 };
    let mut g = vec![vec![0.0; n]; n];
    let mut h = vec![0.0; n];
    for (r, bi) in rows.iter().zip(b) {
        for i in 0..n {
            h[i] += col(r, i) * bi;
            for (j, gij) in g[i].iter_mut().enumerate() {
                *gij += col(r, i) * col(r, j);
            }
        }
    }
    let mut x = vec![0.0; n];
    for _ in 0..20_000 {
        let mut moved = 0.0f64;
        for i in 0..n {
            if g[i][i] <= 0.0 {
                continue;
            }
            let grad: f64 = (0..n).map(|j| g[i][j] * x[j]).sum::<f64>() - h[i];
            let next = (x[i] - grad / g[i][i]).max(0.0);
            moved = moved.max((next - x[i]).abs());
            x[i] = next;
        }
        if moved < 1e-13 {
            break;
        }
    }
    (0..n)
        .map(|j| if norm[j] > 0.0 { x[j] / norm[j] } else { 0.0 })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_and_clamps() {
        // exact: x = (2, 3)
        let rows = vec![vec![1.0, 0.0], vec![0.0, 1.0], vec![1.0, 1.0]];
        let x = nnls(&rows, &[2.0, 3.0, 5.0]);
        assert!((x[0] - 2.0).abs() < 1e-9 && (x[1] - 3.0).abs() < 1e-9);
        // the unconstrained solution has x1 < 0: clamped
        let x = nnls(&[vec![1.0, 1.0], vec![1.0, 2.0]], &[2.0, 1.0]);
        assert!(x[1] == 0.0 && (x[0] - 1.5).abs() < 1e-9);
    }
}
