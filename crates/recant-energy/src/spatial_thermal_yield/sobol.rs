pub use crate::pvt_yield::Sensitivity;
use crate::spatial_yield::sobol as spatial;

/// Keep five disjoint A and B columns of the digitally shifted spatial net.
/// The shift preserves dyadic balance and separates the origin and midpoint.
pub fn pairs() -> impl Iterator<Item = ([f64; 5], [f64; 5])> {
    spatial::pairs().map(|(a, b)| (std::array::from_fn(|i| a[i]), std::array::from_fn(|i| b[i])))
}

pub(super) fn validate(samples: usize) -> Result<(), String> {
    if !(1..=spatial::MAX_SAMPLES).contains(&samples) {
        return Err(format!("samples must be in 1..={}", spatial::MAX_SAMPLES));
    }
    Ok(())
}

/// Base, companion and five single-innovation replacements. Substitution
/// precedes the correlated transform.
pub(super) fn row(a: [f64; 5], b: [f64; 5]) -> [[f64; 5]; 7] {
    let mut points = [a; 7];
    points[1] = b;
    for i in 0..5 {
        points[i + 2][i] = b[i];
    }
    points
}

/// Centered Saltelli first effects and Jansen total effects. Scale by the
/// pooled A/B span before squaring. The sum of squares equals 2 N Var(Y)
/// in these units. Leave finite-sample estimates unclipped.
pub(super) fn indices(rows: &[[f64; 7]]) -> Result<[Sensitivity; 5], String> {
    let pooled = || rows.iter().flat_map(|r| [r[0], r[1]]);
    let lo = pooled().fold(f64::INFINITY, f64::min);
    let span = pooled().fold(f64::NEG_INFINITY, f64::max) - lo;
    let mut result = [Sensitivity::default(); 5];
    if span == 0.0 {
        return Ok(result);
    }
    let scaled = |v: f64| (v - lo) / span;
    let mean = pooled().map(scaled).sum::<f64>() / (2 * rows.len()) as f64;
    let ss = pooled().map(|x| (scaled(x) - mean).powi(2)).sum::<f64>();
    for row in rows {
        let b = scaled(row[1]) - mean;
        for (s, mixed) in result.iter_mut().zip(&row[2..]) {
            let delta = (mixed - row[0]) / span;
            s.s_i += b * delta;
            s.s_ti += delta * delta;
        }
    }
    for s in &mut result {
        s.s_i *= 2.0 / ss;
        s.s_ti /= ss;
        if !s.s_i.is_finite() || !s.s_ti.is_finite() {
            return Err("sensitivity overflow".into());
        }
    }
    Ok(result)
}

/// Estimate the effects of five independent uniform inputs on a scalar.
/// Constant responses have zero indices.
pub fn estimate(samples: usize, f: impl Fn([f64; 5]) -> f64) -> Result<[Sensitivity; 5], String> {
    validate(samples)?;
    let mut rows = Vec::with_capacity(samples);
    for (a, b) in pairs().take(samples) {
        let r = row(a, b).map(&f);
        if r.iter().any(|x| !x.is_finite()) {
            return Err("non-finite response".into());
        }
        rows.push(r);
    }
    indices(&rows)
}
