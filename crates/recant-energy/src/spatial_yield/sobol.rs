pub use crate::pvt_yield::Sensitivity;
use crate::pvt_yield::Sobol;

/// At least 16 base pairs are required. Prefer powers of two and increase
/// the count to check convergence. Each pair costs eight model evaluations.
pub const MIN_SAMPLES: usize = 16;
/// Limit exact quantile storage and total evaluations.
pub const MAX_SAMPLES: usize = 65_536;

pub(super) fn validate(samples: usize) -> Result<(), String> {
    if !(MIN_SAMPLES..=MAX_SAMPLES).contains(&samples) {
        return Err(format!("samples must be in {MIN_SAMPLES}..={MAX_SAMPLES}"));
    }
    Ok(())
}

/// XOR each of the twelve disjoint Joe-Kuo columns with a different
/// 32-bit multiple of the golden-ratio increment. This digital shift
/// preserves dyadic balance and avoids all-zero and all-half rows.
pub fn pairs() -> impl Iterator<Item = ([f64; 6], [f64; 6])> {
    let shift = |row: [f64; 6], offset: u32| {
        std::array::from_fn(|i| {
            let mask = 0x9e37_79b9u32.wrapping_mul(offset + i as u32 + 1);
            let bits = (row[i] * 4_294_967_296.0) as u32;
            f64::from(bits ^ mask) / 4_294_967_296.0
        })
    };
    Sobol::spatial_pairs().map(move |(a, b)| (shift(a, 0), shift(b, 6)))
}

/// Keep A, B and all six A-with-one-B hybrids together.
pub(super) fn row<T: Copy>(
    a: [f64; 6],
    b: [f64; 6],
    evaluate: impl Fn([f64; 6]) -> Result<T, String>,
) -> Result<[T; 8], String> {
    let mut values = [evaluate(a)?; 8];
    values[1] = evaluate(b)?;
    for i in 0..6 {
        let mut ab = a;
        ab[i] = b[i];
        values[i + 2] = evaluate(ab)?;
    }
    Ok(values)
}

/// Compute the centered Saltelli first effect and Jansen total effect.
/// For pooled population variance V, ss = 2 N V. Scale by the sample
/// span before squaring to accommodate small dimensional observables.
pub(super) fn indices(rows: &[[f64; 8]]) -> Result<[Sensitivity; 6], String> {
    let pooled = || rows.iter().flat_map(|r| [r[0], r[1]]);
    let min = pooled().fold(f64::INFINITY, f64::min);
    let span = pooled().fold(f64::NEG_INFINITY, f64::max) - min;
    let mut out = [Sensitivity::default(); 6];
    if span == 0.0 {
        return Ok(out);
    }
    let scale = |x: f64| (x - min) / span;
    let mean = pooled().map(scale).sum::<f64>() / (2 * rows.len()) as f64;
    let ss = pooled().map(|x| (scale(x) - mean).powi(2)).sum::<f64>();
    for r in rows {
        let b = scale(r[1]) - mean;
        for (s, &ab) in out.iter_mut().zip(&r[2..]) {
            let delta = (ab - r[0]) / span;
            s.s_i += b * delta;
            s.s_ti += delta * delta;
        }
    }
    for s in &mut out {
        s.s_i *= 2.0 / ss;
        s.s_ti /= ss;
        if !s.s_i.is_finite() || !s.s_ti.is_finite() {
            return Err("sensitivity overflow".into());
        }
    }
    Ok(out)
}

/// Estimate unclipped variance fractions for a scalar function of six
/// independent uniform inputs. Constant responses have zero effects.
/// Accepts [MIN_SAMPLES] through [MAX_SAMPLES] base pairs.
pub fn estimate(samples: usize, f: impl Fn([f64; 6]) -> f64) -> Result<[Sensitivity; 6], String> {
    validate(samples)?;
    let mut rows = Vec::with_capacity(samples);
    for (a, b) in pairs().take(samples) {
        let values = row(a, b, |x| Ok(f(x)))?;
        if !values.iter().all(|x| x.is_finite()) {
            return Err("non-finite response".into());
        }
        rows.push(values);
    }
    indices(&rows)
}
