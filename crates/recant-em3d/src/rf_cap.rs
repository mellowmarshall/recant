use crate::{
    EPS0, Family, Geometry, Loop, Result, positive,
    quad::{Grid, axis},
};
use std::f64::consts::TAU;

pub(crate) struct Parasitics {
    pub interturn: f64,
    pub shield: f64,
    pub terminals: f64,
    pub loss: f64,
}

impl Parasitics {
    pub fn total(&self) -> f64 {
        self.interturn + self.shield + self.terminals
    }
}

fn grid_axis(stops: Vec<f64>, fine: f64, refine: usize) -> Result<Vec<f64>> {
    axis(stops, 1e11, |_, span| {
        let n = ((span / fine).ceil() as usize).clamp(2, 4) * refine;
        (span, n)
    })
}

pub(crate) fn extract(d: &Geometry, loops: &[Loop], refine: usize) -> Result<Parasitics> {
    let w = d.width_m;
    let t = d.thickness_m;
    let (dist, epsilon, loss, pad, gap) = match d.family {
        Family::Air => (4. * d.radius_m, 1., 0.001, 0.20e-12, 0.),
        Family::Pcb => (1.6e-3, 4.2, 0.016, 0.25e-12, 1.6e-3),
        Family::Package => (0.25e-3, 3.4, 0.008, 0.06e-12, 0.15e-3),
        Family::Chip => (6e-6, 3.9, 0.004, 0.04e-12, 3e-6),
    };
    let round = d.family.round();
    let hw = if round { 0.443113 * w } else { 0.5 * w };
    let ht = if round { hw } else { 0.5 * t };
    let top = loops.last().unwrap().z;
    let far = 3. * d.radius_m + top;
    let mut xs = vec![0., far];
    let mut zs = vec![-dist - ht, -ht, top + far];
    for a in loops {
        xs.extend([a.radius - hw, a.radius + hw]);
        zs.extend([a.z - ht, a.z + ht]);
    }
    for v in [1., 2., 4., 8., 16., 32., 64.] {
        let dx = v * w;
        let z = top + ht + dx;
        if z < top + far {
            zs.push(z);
        }
        if dx < dist {
            zs.push(-ht - dx);
        }
        let x = d.radius_m + hw + dx;
        if x < far {
            xs.push(x);
        }
        let inner = loops.last().unwrap().radius - hw - dx;
        if inner > 0. {
            xs.push(inner);
        }
    }
    let grid = Grid {
        mirror_x: false,
        x: grid_axis(xs, w / 4., refine)?,
        z: grid_axis(zs, t / 3., refine)?,
    };
    let volts: Vec<_> = (0..d.turns)
        .map(|i| (i as f64 + 0.5) / d.turns as f64 - 0.5)
        .collect();
    let boundary = |x: f64, z: f64| {
        if z <= -dist - ht + 1e-10 {
            return Some((0, 0.));
        }
        loops
            .iter()
            .position(|a| (x - a.radius).abs() <= hw + 1e-10 && (z - a.z).abs() <= ht + 1e-10)
            .map(|i| (i, 1.))
    };
    let eps = |x: f64, z: f64| {
        TAU * x
            * if z < -ht || d.family == Family::Package {
                epsilon
            } else if d.family == Family::Chip {
                2.7
            } else {
                1.
            }
    };
    let cm = grid.capacitance(d.turns, boundary, eps)?;
    let mut shield = 0.;
    let mut interturn = 0.;
    for (i, row) in cm.iter().enumerate() {
        shield += row.iter().sum::<f64>().max(0.) * volts[i].powi(2);
        for (j, &v) in row[..i].iter().enumerate() {
            interturn += (-v).max(0.) * (volts[i] - volts[j]).powi(2);
        }
    }
    let crossover = if gap > 0. {
        EPS0 * epsilon * w * w / gap * volts.iter().map(|v| (v + 0.5).powi(2)).sum::<f64>()
    } else {
        0.
    };
    let cp = Parasitics {
        interturn,
        shield,
        terminals: pad + crossover,
        loss,
    };
    if !positive(cp.total()) || !positive(shield) || !positive(interturn) {
        return Err("invalid electrostatic energy");
    }
    Ok(cp)
}
