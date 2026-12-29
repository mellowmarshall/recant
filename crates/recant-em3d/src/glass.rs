use crate::{
    Result, positive,
    quad::{Grid, axis},
    srf,
};
use serde_json::{Value, json};
use std::f64::consts::{PI, TAU};

pub(crate) struct Spiral {
    pub mhz: u32,
    pub diameter: f64,
    pub width: f64,
    pub space: f64,
    pub turns: f64,
    pub gap: f64,
}

const SCALE: f64 = 1.8;
const TOL: f64 = 1e-9;
const H: f64 = 480e-6;
const T: f64 = 25e-6;

impl Spiral {
    pub fn design(&self) -> Value {
        json!({
            "outer_diam_um": self.diameter,
            "trace_w_um": self.width,
            "space_um": self.space,
            "turns": self.turns,
            "cu_thick_um": 25.0,
            "glass_thick_um": 480.0,
            "underpass_gap_um": self.gap,
            "freq_ghz": self.mhz as f64 / 1000.,
            "ground_plane_modeled": true,
            "ground_plane_role": "induced_eddy_plane_not_port_return",
            "ground_plane_thick_um": 10.0,
            "ground_plane_nhinc": 5
        })
    }

    fn overlap(&self) -> Result<f64> {
        let w = self.width * 1e-6;
        let g = self.gap * 1e-6;
        let m = (3. * w).max(8. * g);
        let x = axis(vec![-m, -0.5 * w, 0.5 * w, m], 1e11, |_, _| {
            ((w * 0.25).min(g * 0.55) / SCALE, 1)
        })?;
        let z = axis(vec![-g, -0., T, m], 1e11, |_, _| {
            ((T * 0.35).min(g * 0.45) / SCALE, 1)
        })?;
        let grid = Grid {
            mirror_x: true,
            x,
            z,
        };
        let c = grid.capacitance(
            1,
            |x, z| {
                if x.abs() <= w * 0.5 + TOL && (-TOL..=T + TOL).contains(&z) {
                    Some((0, 1.))
                } else if z <= -g + TOL {
                    Some((0, 0.))
                } else {
                    None
                }
            },
            |_, z| if z < 0. { 5.1 } else { 2.7 },
        )?;
        Ok(c[0][0] * self.turns * w)
    }

    pub fn capacitance(&self) -> Result<Caps> {
        let w = self.width * 1e-6;
        let s = self.space * 1e-6;
        let n = self.turns.ceil() as usize;
        let r0 = (self.diameter - self.width) * 0.5e-6;
        let radii: Vec<_> = (0..n)
            .map(|i| (r0 - i as f64 * (w + s)) * 8. * (PI / 8.).sin() / PI)
            .collect();
        let outer = radii[0] + 0.5 * w;
        let mut stops = vec![0., (2.2 * outer).max(outer + 2.5 * H)];
        for &r in &radii {
            stops.extend([r - 0.5 * w, r + 0.5 * w]);
        }
        let pass = H + T * 1.4;
        let x = axis(stops, 1e11, |_, _| ((w * 0.45).max(s * 0.65) / SCALE, 1))?;
        let z = axis(
            vec![0., H, H + T, pass, H + 0.8 * self.diameter * 1e-6],
            1e11,
            |z, _| (if z < H { H / 12. } else { H / 10. } / SCALE, 1),
        )?;
        let grid = Grid {
            mirror_x: false,
            x,
            z,
        };
        let cm = grid.capacitance(
            n,
            |x, z| {
                if z <= TOL {
                    return Some((0, 0.));
                }
                if z < H - TOL || z > H + T + TOL {
                    return None;
                }
                radii
                    .iter()
                    .position(|r| (x - r).abs() <= w * 0.5 + TOL)
                    .map(|i| (i, 1.))
            },
            |r, z| {
                TAU * r
                    * if z < H {
                        5.1
                    } else if z < pass {
                        2.7
                    } else {
                        1.
                    }
            },
        )?;
        let mut sub = 0.;
        let mut between = 0.;
        for i in 0..n {
            let weight = (self.turns - i as f64).min(1.);
            sub += weight * cm[i].iter().sum::<f64>().max(0.);
            if i > 0 {
                between += weight * (-cm[i][i - 1]).max(0.) / self.turns.powi(2);
            }
        }
        Ok(Caps {
            port: sub / 2.,
            total: sub / 2. + between + self.overlap()?,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Caps {
    pub port: f64,
    pub total: f64,
}

pub(crate) struct Port {
    pub l: f64,
    pub r: f64,
    pub dc: f64,
    pub q: f64,
    pub winding: f64,
    pub effective_r: f64,
    pub effective_l: f64,
    pub resonance: f64,
}

impl Caps {
    pub fn evaluate(&self, f: f64, [x, r, dc]: [f64; 3]) -> Result<Port> {
        let w = TAU * f;
        let l = x / w;
        let den = r * r + x * x;
        let g = r / den + w * self.port * 0.003;
        let b = x / den - w * self.total;
        let q = b / g;
        let resonance = srf(l, self.total, r)?;
        if !positive(q) || resonance <= f {
            return Err("spiral at or above resonance");
        }
        Ok(Port {
            l,
            r,
            dc,
            q,
            winding: x / r,
            effective_r: g / (g * g + b * b),
            effective_l: b / (g * g + b * b) / w,
            resonance,
        })
    }
}
