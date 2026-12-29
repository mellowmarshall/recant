use crate::{Family, Geometry, Loop, MU0, Result, inductance, positive};
use std::f64::consts::{PI, TAU};

type Point = [f64; 3];
fn delta(a: Point, b: Point) -> Point {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

struct Segment {
    start: Point,
    direction: Point,
    length: f64,
}

impl Segment {
    fn new(a: Point, b: Point) -> Self {
        let diff = delta(b, a);
        let length = dot(diff, diff).sqrt();
        Self {
            start: a,
            direction: diff.map(|x| x / length),
            length,
        }
    }

    fn coupling(&self, b: &Self, gmd: f64) -> f64 {
        let mut sum = 0.;
        for (u, weight) in [
            (0.1127016653792583, 5. / 18.),
            (0.5, 4. / 9.),
            (0.8872983346207417, 5. / 18.),
        ] {
            let offset: Point = std::array::from_fn(|i| {
                self.start[i] + u * self.length * self.direction[i] - b.start[i]
            });
            let projection = dot(offset, b.direction);
            let dist = ((dot(offset, offset) - projection * projection).max(0.) + gmd * gmd).sqrt();
            sum +=
                weight * ((projection / dist).asinh() + ((b.length - projection) / dist).asinh());
        }
        sum * dot(self.direction, b.direction) * self.length
    }

    fn partial(&self, gmd: f64) -> f64 {
        2. * (self.length * (self.length / gmd).asinh() - self.length.hypot(gmd) + gmd)
    }
}

fn path(d: Geometry, segments: usize) -> Vec<Segment> {
    let point = |k: usize| {
        let turn = k as f64 / segments as f64;
        let (r, z) = if d.family == Family::Air {
            (d.radius_m, d.pitch_m * turn)
        } else {
            (d.radius_m + d.pitch_m * (0.5 - turn), 0.)
        };
        let (sin, cos) = (TAU * turn).sin_cos();
        [r * cos, r * sin, z]
    };
    (0..segments * d.turns)
        .map(|k| Segment::new(point(k), point(k + 1)))
        .collect()
}

fn partial_inductance(segments: &[Segment], gmd: f64) -> f64 {
    let mut l = 0.;
    for (i, a) in segments.iter().enumerate() {
        l += a.partial(gmd);
        for b in &segments[..i] {
            l += 2. * a.coupling(b, gmd);
        }
    }
    l * MU0 / (4. * PI)
}

pub(crate) fn correction(d: Geometry, rings: &[Loop]) -> Result<f64> {
    let gmd = if d.family.round() {
        d.width_m / 2.
    } else {
        (-1.5f64).exp() * d.width_m
    };
    let uniform: Vec<_> = rings.iter().map(|&a| Loop { wire: gmd, ..a }).collect();
    let partial = partial_inductance(&path(d, 32), gmd);
    if !positive(partial) {
        return Err("invalid spiral path");
    }
    Ok(partial - inductance(&uniform)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn three_dimensional_helix_convergence() {
        let d = Geometry {
            family: Family::Air,
            radius_m: 0.005,
            width_m: 0.001,
            thickness_m: 0.001,
            pitch_m: 0.0025,
            turns: 3,
        };
        let l = |n| partial_inductance(&path(d, n), d.width_m / 2.);
        let fine = l(64);
        assert!((l(32) / fine - 1.).abs() < 0.01);
        assert!((fine / 70.45407358814785e-9 - 1.).abs() < 0.05);
    }
}
