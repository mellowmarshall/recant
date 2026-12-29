use crate::{Result, bdf2::Stepper, circuit::Circuit, ledger::Ledger, lut::Table};

pub struct Orbit {
    pub trace: Vec<Vec<f64>>,
    pub ledger: Ledger,
    pub period: f64,
    pub closure: f64,
    pub quad_phase_err_deg: f64,
    pub shots: usize,
    pub iterations: usize,
    pub fill: usize,
}

struct Return {
    end: [Vec<f64>; 2],
    period: f64,
    residual: Vec<f64>,
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn coefficients(history: &[Return]) -> Option<Vec<f64>> {
    let (last, prev) = history.split_last()?;
    let mut q: Vec<Vec<f64>> = Vec::new();
    let mut r = [[0.; 4]; 4];
    let mut b = Vec::new();
    for (j, p) in prev.iter().enumerate() {
        let mut col: Vec<_> = p
            .residual
            .iter()
            .zip(&last.residual)
            .map(|(a, b)| a - b)
            .collect();
        for (i, base) in q.iter().enumerate() {
            r[i][j] = dot(&col, base);
            for (x, y) in col.iter_mut().zip(base) {
                *x -= r[i][j] * y;
            }
        }
        let norm = dot(&col, &col).sqrt();
        if norm <= 1e-6 * r[0][0] {
            return None;
        }
        r[j][j] = norm;
        for x in &mut col {
            *x /= norm;
        }
        b.push(-dot(&col, &last.residual));
        q.push(col);
    }
    for j in (0..b.len()).rev() {
        b[j] /= r[j][j];
        for i in 0..j {
            b[i] -= r[i][j] * b[j];
        }
    }
    (b.iter().map(|x| x.abs()).sum::<f64>() < 4.).then_some(b)
}

fn crossing(v: &[Vec<f64>], middle: f64, n: usize, steps: usize) -> Result<f64> {
    let mut hits = v.windows(2).enumerate().filter_map(|(i, p)| {
        let (a, b) = (p[0][4], p[1][4]);
        if a >= middle || b < middle {
            return None;
        }
        let position = i as f64 - 1. + (middle - a) / (b - a);
        ((position - n as f64).abs() < 0.18 * steps as f64).then_some(position)
    });
    match (hits.next(), hits.next()) {
        (Some(t), None) => Ok(t),
        _ => Err("lost quadrature lock at the Poincare section".into()),
    }
}

pub fn solve(c: &Circuit, lut: &[Table], steps: usize) -> Result<Orbit> {
    let mut engine = Stepper::new(c, lut);
    let n = steps * c.orbit;
    let mut state = [c.initial.clone(), c.initial.clone()];
    let mut period = c.hz.recip();
    let mut history = Vec::new();
    for shots in 1..=40 {
        let mut shot = engine.march(&state, period, steps)?;
        let v = &shot.v;
        let position = if c.tank.is_some() {
            crossing(v, c.vdd / 2., n, steps)?
        } else {
            n as f64
        };
        let closure = v[n..n + 2]
            .iter()
            .flatten()
            .zip(state.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0., f64::max);
        if closure < 1e-6 {
            shot.ledger.validate()?;
            shot.v.truncate(n + 2);
            shot.v.drain(..2);
            return Ok(Orbit {
                quad_phase_err_deg: crate::parity::quadrature(c, &shot.v)?,
                trace: shot.v,
                period,
                closure,
                shots,
                ledger: shot.ledger,
                iterations: engine.iterations,
                fill: engine.matrix.fill(),
            });
        }
        if c.tank.is_none() {
            state = [v[n].clone(), v[n + 1].clone()];
            continue;
        }
        let k = position as usize;
        let frac = position - k as f64;
        let end = [k, k + 1].map(|i| {
            v[i].iter()
                .zip(&v[i + 1])
                .map(|(a, b)| a + (b - a) * frac)
                .collect::<Vec<_>>()
        });
        let next = period * position / n as f64;
        let mut residual: Vec<_> = end
            .iter()
            .flatten()
            .zip(state.iter().flatten())
            .map(|(a, b)| a - b)
            .collect();
        residual.push((next - period) * c.hz);
        state = end.clone();
        period = next;
        history.push(Return {
            end,
            period,
            residual,
        });
        if history.len() > 5 {
            history.remove(0);
        }
        let base = history.last().unwrap();
        if let Some(weights) = coefficients(&history) {
            for (w, prev) in weights.iter().zip(&history) {
                for ((x, a), b) in state
                    .iter_mut()
                    .flatten()
                    .zip(prev.end.iter().flatten())
                    .zip(base.end.iter().flatten())
                {
                    *x += w * (a - b);
                }
                period += w * (prev.period - base.period);
            }
        }
    }
    Err("PSS did not close in 40 shots".into())
}
