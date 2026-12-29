use crate::{
    Result,
    case::{Case, Stimulus},
    energy::Window,
    raw::Trace,
};
use serde::Serialize;
use std::f64::consts::TAU;

pub(crate) fn crossings(
    t: &Trace,
    name: &str,
    level: f64,
    rising: bool,
    after: f64,
) -> Result<Vec<f64>> {
    let wave = t.wave(name)?;
    Ok(wave
        .windows(2)
        .enumerate()
        .filter_map(|(i, w)| {
            if (w[0] >= level) == rising || (w[1] >= level) != rising {
                return None;
            }
            let at = t.t[i] + (t.t[i + 1] - t.t[i]) * (level - w[0]) / (w[1] - w[0]);
            (at >= after).then_some(at)
        })
        .collect())
}

pub(crate) struct Cycle {
    pub a: f64,
    pub b: f64,
    pub clean: bool,
    pub gaps: [f64; 4],
    pub peak: Option<f64>,
}

pub(crate) struct Edges {
    pub rows: Vec<Cycle>,
    pub oscillating: bool,
}

pub(crate) fn cycles(t: &Trace, c: &Case, after: f64) -> Result<Edges> {
    let period = 1. / c.freq_hz;
    let up = (0..4)
        .map(|k| crossings(t, &format!("d_ck{k}"), c.vdd / 2., true, after))
        .collect::<Result<Vec<_>>>()?;
    let down = crossings(t, "d_ck0", c.vdd / 2., false, after)?;
    let mut rows = Vec::new();
    for pair in up[0].windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let dt = b - a;
        let mut clean = 0.70 * period < dt && dt < 1.35 * period;
        let mut marks = [a, 0., 0., 0., b];
        for k in 1..4 {
            let lo = up[k].partition_point(|x| *x < a);
            let hi = up[k].partition_point(|x| *x < b);
            clean &= hi == lo + 1;
            marks[k] = up[k][lo..hi].first().copied().unwrap_or(f64::NAN);
        }
        let gaps = std::array::from_fn(|k| (marks[k + 1] - marks[k]) * 360. / dt);
        clean &= gaps.iter().all(|g| *g > 0.);
        let lo = down.partition_point(|x| *x <= a);
        let hi = down.partition_point(|x| *x < a + 0.85 * dt);
        let peak = (hi == lo + 1).then(|| (a + down[lo]) / 2.);
        rows.push(Cycle {
            a,
            b,
            clean,
            gaps,
            peak,
        });
    }
    Ok(Edges {
        rows,
        oscillating: up
            .iter()
            .all(|x| x.last().is_some_and(|s| t.end() - s < 1.35 * period)),
    })
}

pub(crate) fn quadrature(rows: &[Cycle]) -> Option<f64> {
    let mut worst = 0_f64;
    for row in rows {
        let mut offset = 0.;
        for gap in row.gaps {
            if !gap.is_finite() {
                return None;
            }
            offset += gap - 90.;
            worst = worst.max((gap - 90.).abs()).max(offset.abs());
        }
    }
    Some(worst)
}

pub(crate) fn fundamental(w: Window, f: f64, wave: impl Fn(usize) -> f64) -> (f64, f64) {
    let angle = |k: usize| -TAU * f * w.trace.t[k];
    let scale = 2. / (w.b - w.a);
    (
        scale * w.work(|k| wave(k) * angle(k).cos(), |_| 1.),
        scale * w.work(|k| wave(k) * angle(k).sin(), |_| 1.),
    )
}

pub(crate) fn phase_error(w: Window, f: f64) -> Result<[f64; 4]> {
    let mut angles = [0.; 4];
    for (k, value) in angles.iter_mut().enumerate() {
        let wave = w.trace.wave(&format!("d_ck{k}"))?;
        let (re, im) = fundamental(w, f, |i| wave[i]);
        *value = im.atan2(re).to_degrees();
    }
    Ok(std::array::from_fn(|k| {
        (angles[k] - angles[0] + 90. * k as f64 + 180.).rem_euclid(360.) - 180.
    }))
}

pub(crate) type Word = [(u8, u8); 3];

pub(crate) fn state(step: isize) -> Word {
    let mut a = [0, 0, 0];
    for _ in 0..step.rem_euclid(48) {
        a = [(a[2] + 2) % 16, (a[0] + 3) % 16, (a[1] + 15) % 16];
    }
    [(3, a[0]), (1, a[1]), (2, a[2])]
}

#[derive(Clone, Copy)]
pub(crate) struct Reading {
    pub word: Word,
    pub bad: usize,
    pub worst: f64,
}

pub(crate) fn decode(pairs: &[[f64; 2]; 18], vdd: f64) -> Reading {
    let mut digits = [0u8; 3];
    let mut bad = 0;
    let mut worst = 0_f64;
    for (bit, &[low, high]) in pairs.iter().enumerate() {
        let one = high > low;
        digits[bit / 6] = (digits[bit / 6] << 1) | u8::from(one);
        let (cold, hot) = if one { (low, high) } else { (high, low) };
        for error in [cold.abs(), (hot - vdd).abs()] {
            bad += usize::from(!error.is_finite() || error >= 0.12 * vdd);
            worst = worst.max(error);
        }
    }
    Reading {
        word: digits.map(|v| (v >> 4, v & 15)),
        bad,
        worst,
    }
}

pub(crate) fn read(t: &Trace, when: f64, vdd: f64) -> Result<Reading> {
    if !(t.t[0]..=t.end()).contains(&when) {
        return Err("word outside trace".into());
    }
    let s = t.at(when);
    let mut pairs = [[0.; 2]; 18];
    for (bit, pair) in pairs.iter_mut().enumerate() {
        for (polarity, v) in pair.iter_mut().enumerate() {
            *v = s.get(t.wave(&format!("x0b{bit:02}c0z{polarity}h"))?);
        }
    }
    Ok(decode(&pairs, vdd))
}

#[derive(Default, Serialize)]
pub(crate) struct Logic {
    pub first: Option<isize>,
    pub words: usize,
    pub word_errors: usize,
    pub bad_rails: usize,
    pub rail_checks: usize,
    #[serde(rename = "worst_rail_mV")]
    pub worst: f64,
}

impl Logic {
    pub fn valid(&self) -> bool {
        self.words > 0 && self.bad_rails == 0 && self.word_errors == 0
    }
    pub fn record(&mut self, r: Reading, stimulus: Stimulus, step: isize) {
        self.words += 1;
        self.bad_rails += r.bad;
        self.rail_checks += 36;
        self.worst = self.worst.max(r.worst * 1e3);
        let expected = if stimulus == Stimulus::AllZero {
            [(0, 0); 3]
        } else {
            let first = self
                .first
                .get_or_insert_with(|| (0..48).find(|&n| state(n) == r.word).unwrap_or(0));
            state(*first + step)
        };
        self.word_errors += usize::from(expected != r.word);
    }
}
