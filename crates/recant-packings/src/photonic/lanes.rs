use crate::Tile;

pub(super) fn dot_int_slice(row: &[(usize, i128)], values: &[i128]) -> Result<f64, String> {
    let mut sum = 0i128;
    for &(i, coeff) in row {
        let prod = coeff
            .checked_mul(values[i])
            .ok_or("optical lane integer mul overflow")?;
        sum = sum
            .checked_add(prod)
            .ok_or("optical lane integer add overflow")?;
    }
    Ok(sum as f64)
}

pub(super) fn dot_f64_slice(row: &[(usize, f64)], values: &[f64]) -> f64 {
    let mut sum = 0.0f64;
    for &(i, coeff) in row {
        sum += coeff * values[i];
    }
    sum
}

pub(super) struct OpticalLane {
    pub(super) left: Vec<(usize, i128)>,
    pub(super) right: Vec<(usize, i128)>,
    pub(super) s: f64,
    pub(super) t: f64,
}

pub(super) fn encode(tile: &Tile) -> Result<Vec<OpticalLane>, String> {
    let u = tile.u.checked_rows()?;
    let v = tile.v.checked_rows()?;
    Ok(u.into_iter()
        .zip(v)
        .map(|(a, b)| {
            let s: f64 = a.values().map(|c| c.unsigned_abs() as f64).sum();
            let t: f64 = b.values().map(|c| c.unsigned_abs() as f64).sum();
            OpticalLane {
                left: a.into_iter().collect(),
                right: b.into_iter().collect(),
                s,
                t,
            }
        })
        .collect())
}
