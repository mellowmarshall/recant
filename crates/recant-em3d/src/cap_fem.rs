use crate::{
    Result, Winding,
    coil_fem::Window,
    quad::{Grid, axis},
};
use std::f64::consts::TAU;
const TOL: f64 = 1e-9;

pub(crate) fn winding(d: &Winding, w: &Window) -> Result<f64> {
    let b = w.bundle;
    let a = w.inner;
    let sec = d.bobbin_sections;
    let half = w.core.map_or(w.half, |c| c.h / 2.);
    let wall = w.core.map_or(0., |c| c.wall);
    let base = -half + wall;
    let mut boxes = Vec::new();
    let mut rs = Vec::new();
    let mut zs = Vec::new();
    let mut flanges = Vec::new();
    let mut high: f64 = 0.;
    for s in 0..sec {
        let lo = base + s as f64 * (w.section + 0.8e-3);
        if s > 0 {
            flanges.push((lo - 0.8e-3, lo));
            zs.extend([lo - 0.8e-3, lo]);
        }
        for k in 0..d.turns / sec + usize::from(s < d.turns % sec) {
            let layer = k / w.per_layer;
            let pos = k % w.per_layer;
            let j = if layer.is_multiple_of(2) {
                pos
            } else {
                w.per_layer - 1 - pos
            };
            let r = a + 0.5 * b + layer as f64 * 0.866 * b;
            let z = lo + (j as f64 + 0.5) * b;
            let bounds = [r - 0.31 * b, r + 0.31 * b, z - 0.31 * b, z + 0.31 * b];
            rs.extend(&bounds[..2]);
            zs.extend(&bounds[2..]);
            high = high.max(bounds[1]);
            boxes.push(bounds);
        }
    }
    let (left, right, top, radial, axial, small, coarse_z) = if let Some(c) = w.core {
        rs.extend([c.post, c.post + c.wall, c.window]);
        zs.extend([-half, base, -base, half]);
        (
            c.post,
            c.window,
            half,
            (a - 0.3 * b, high + 0.3 * b),
            (base, -base),
            0.14,
            28.,
        )
    } else {
        let right = (high * 2.5).max(3.6 * half);
        let top = (3.2 * half).max(2.2 * high);
        rs.extend([0., right]);
        zs.extend([-top, top]);
        (
            0.,
            right,
            top,
            (a - 0.4 * b, high + 0.4 * b),
            (-half - 0.4 * b, half + 0.4 * b),
            0.16,
            26.,
        )
    };
    let refine = |stops, range: (f64, f64), big: f64| {
        axis(stops, 1e10, |mid, span| {
            let fine = mid >= range.0 && mid <= range.1;
            let step = if fine { small * b } else { big };
            (
                (step / 1.25).max(1e-7),
                if fine && span < 0.5 * b { 2 } else { 1 },
            )
        })
    };
    let grid = Grid {
        mirror_x: false,
        x: refine(rs, radial, (right - left) / 18.)?,
        z: refine(zs, axial, 2. * top / coarse_z)?,
    };
    let boundary = |r: f64, z: f64| {
        if r >= right - TOL || z.abs() >= top - TOL || (w.core.is_some() && r <= left + TOL) {
            return Some((0, 0.5));
        }
        boxes
            .iter()
            .position(|[r0, r1, z0, z1]| {
                r >= r0 - TOL && r <= r1 + TOL && z >= z0 - TOL && z <= z1 + TOL
            })
            .map(|i| (0, i as f64 / (d.turns - 1).max(1) as f64))
    };
    let eps = |r: f64, z: f64| {
        let bobbin = w.core.is_some_and(|c| {
            r < c.post + wall
                || z.abs() > half - wall
                || flanges.iter().any(|&(low, high)| z >= low && z <= high)
        });
        let wind = if w.core.is_some() {
            r >= a
        } else {
            r >= a - 0.2 * b && z.abs() <= half
        };
        TAU * r
            * if bobbin {
                3.
            } else if wind && r <= high + 0.2 * b {
                1.8
            } else {
                1.
            }
    };
    Ok(grid.capacitance(1, boundary, eps)?[0][0].max(0.05e-12))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parallel_plates() {
        let grid = Grid {
            mirror_x: false,
            x: vec![-0.5, 0., 0.5],
            z: vec![0., 0.0005, 0.001],
        };
        let c = grid
            .capacitance(1, |_, z| (z != 0.0005).then_some((0, z * 1e3)), |_, _| 3.9)
            .unwrap()[0][0];
        assert!((c / (crate::EPS0 * 3900.) - 1.).abs() < 1e-12);
    }
}
