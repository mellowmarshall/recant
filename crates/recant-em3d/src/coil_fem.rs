use crate::{
    MU0, Result, cap_fem,
    core_loss::{Core, Flux, Material},
    peec::strand_factors,
    positive,
    quad::{Grid, axis},
    sigma, srf,
};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

#[doc = "Wound coil geometry and operating conditions. Lengths are in mm."]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Winding {
    #[doc = "RM6I, RM8I, RM10I or AIR_SOLENOID."]
    pub core: String,
    #[doc = "Ferrite grade or air."]
    pub material: String,
    #[doc = "Turn count."]
    pub turns: usize,
    #[doc = "Ground center post gap."]
    pub air_gap_mm: f64,
    #[doc = "Bare copper diameter."]
    pub strand_diam_mm: f64,
    #[doc = "Strands per bundle."]
    pub strands: usize,
    #[doc = "Distance from bobbin wall."]
    pub standoff_mm: f64,
    #[doc = "Operating frequency."]
    pub freq_hz: f64,
    #[doc = "Winding voltage."]
    pub v_ac_rms_v: f64,
    #[doc = "Ambient temperature."]
    pub ambient_c: f64,
    #[doc = "Air coil mean radius."]
    pub air_radius_mm: f64,
    #[doc = "Air coil axial length."]
    pub air_length_mm: f64,
    #[doc = "Winding sections."]
    pub bobbin_sections: usize,
    #[doc = "Select upper loss tangent."]
    pub worst_case_core_loss: bool,
    #[doc = "Insulation loss tangent."]
    pub tan_delta_ins: f64,
}

#[derive(Serialize, Debug)]
#[doc = "Converged coil response with the dielectric loss referred to the series branch."]
pub struct WoundResult {
    #[doc = "Inductance."]
    pub l_h: f64,
    #[doc = "DC resistance."]
    pub r_dc_ohm: f64,
    #[doc = "Copper AC resistance."]
    pub r_ac_cu_ohm: f64,
    #[doc = "Core loss."]
    pub r_core_ohm: f64,
    #[doc = "Dielectric loss."]
    pub r_diel_ohm: f64,
    #[doc = "Total series resistance."]
    pub r_ac_ohm: f64,
    #[doc = "Electrostatic capacitance."]
    pub c_p_f: f64,
    #[doc = "Damped resonance."]
    pub f_srf_hz: f64,
    #[doc = "Series Q."]
    pub q_winding: f64,
    #[doc = "Interface B port Q."]
    pub q_eff: f64,
    #[doc = "Temperature rise."]
    pub delta_t_k: f64,
}

pub(crate) struct Window {
    pub core: Option<Core>,
    pub bundle: f64,
    pub inner: f64,
    pub outer: f64,
    pub half: f64,
    pub section: f64,
    pub per_layer: usize,
}

impl Window {
    fn new(d: &Winding) -> Result<Self> {
        let core = Core::get(&d.core)?;
        let sec = d.bobbin_sections;
        if !(1..=6).contains(&sec)
            || !(1..=512).contains(&d.turns)
            || d.turns < sec
            || !(1..=2000).contains(&d.strands)
            || ![
                d.freq_hz,
                d.strand_diam_mm,
                d.air_radius_mm,
                d.air_length_mm,
                d.v_ac_rms_v,
            ]
            .into_iter()
            .all(positive)
            || ![d.standoff_mm, d.air_gap_mm, d.tan_delta_ins]
                .into_iter()
                .all(|x| x.is_finite() && x >= 0.)
            || !(-100.0..180.).contains(&d.ambient_c)
        {
            return Err("invalid winding");
        }
        let bundle = d.strand_diam_mm * 1e-3 * (d.strands as f64 / 0.58).sqrt() * 1.15;
        let section = if let Some(c) = core {
            if d.air_gap_mm > c.gap {
                return Err("gap exceeds window");
            }
            (c.h - 2. * c.wall - (sec - 1) as f64 * 0.8e-3) / sec as f64
        } else {
            if sec != 1 || d.material != "air" || d.air_gap_mm != 0. || d.standoff_mm != 0. {
                return Err("invalid air winding");
            }
            d.air_length_mm * 1e-3
        };
        let per_layer = (section / bundle).floor() as usize;
        if per_layer == 0 || bundle < 1e-6 {
            return Err("bundle does not fit");
        }
        let turns = d.turns.div_ceil(sec);
        let layers = turns.div_ceil(per_layer);
        let build = bundle * (1. + 0.866 * (layers - 1) as f64);
        let (inner, outer, half) = if let Some(c) = core {
            let inner = c.post + c.wall + d.standoff_mm * 1e-3;
            let limit = c.window - 0.35e-3;
            if inner + build > limit + 1e-9 {
                return Err("winding overflows bobbin");
            }
            (
                inner,
                (inner + build.max(0.2e-3)).min(limit),
                0.5 * sec as f64 * turns.min(per_layer) as f64 * bundle,
            )
        } else {
            let inner = d.air_radius_mm * 1e-3 - 0.5 * build;
            if inner <= 0. {
                return Err("winding crosses axis");
            }
            (inner, inner + build, 0.5 * section)
        };
        Ok(Self {
            core,
            bundle,
            inner,
            outer,
            half,
            section,
            per_layer,
        })
    }

    fn field(&self, d: &Winding, mat: &Material, area: f64) -> Result<Flux> {
        let (a, b, h) = (self.inner, self.outer, self.half);
        let gap = 0.5 * (d.air_gap_mm + 0.004) * 1e-3;
        let (rs, zs, dr, dz) = if let Some(c) = self.core {
            (
                vec![0., c.post, a, b, c.window, c.outer, 1.9 * c.outer],
                vec![0., gap, h, c.h / 2., c.total / 2., c.total * 0.95],
                c.outer / 44.,
                c.total / 44.,
            )
        } else {
            (
                vec![0., a, b, (3.8 * b).max(5. * h)],
                vec![0., h, (5.6 * h).max(3.5 * b)],
                b / 14.,
                b.max(h) / 14.,
            )
        };
        let grid = Grid {
            mirror_x: false,
            x: axis(rs, 1e10, |_, _| (dr, 1))?,
            z: axis(zs, 1e10, |_, _| (dz, 1))?,
        };
        let inside = |r: f64, z: f64| r >= a && r <= b && z <= h;
        let mu = |r: f64, z: f64| {
            if let Some(c) = self.core
                && z <= 0.5 * c.total
            {
                if r <= c.post && z >= gap {
                    return mat.mu;
                }
                if r <= c.outer && (z >= 0.5 * c.h || r >= c.window) {
                    return 1. + c.fill * (mat.mu - 1.);
                }
            }
            1.
        };
        let far_r = grid.x[grid.x.len() - 1];
        let far_z = grid.z[grid.z.len() - 1];
        let psi = grid.solve(
            1,
            |r, z| (r == 0. || r >= far_r || z >= far_z).then_some((0, 0.)),
            |r, z| {
                (
                    1. / (MU0 * mu(r, z) * r),
                    if inside(r, z) {
                        d.turns as f64 / area
                    } else {
                        0.
                    },
                )
            },
        )?;
        let mut flux = Flux::default();
        grid.elements(|nodes, p| {
            let [x, y] = p.gradient(nodes, &psi[0]);
            let b2 = (x * x + y * y) / p.x.powi(2);
            let volume = 2. * TAU * p.x * p.weight;
            let rel = mu(p.x, p.z);
            let k = MU0 * rel;
            flux.l += b2 * volume / k;
            if inside(p.x, p.z) {
                flux.h2 += b2 * volume / (k * k);
            }
            if rel > 1. {
                flux.b2 += b2 * volume;
                flux.max_b = flux.max_b.max(b2.sqrt());
                flux.beta_integral += b2.powf(0.5 * mat.beta) * volume;
            }
        });
        Ok(flux)
    }
}

#[doc = "Solve the axisymmetric field, electrostatic energy and temperature feedback."]
pub fn solve_winding(d: &Winding) -> Result<WoundResult> {
    Prepared::new(d)?.at(d.freq_hz, d.ambient_c, d.worst_case_core_loss)
}

pub(crate) struct Prepared<'a> {
    design: &'a Winding,
    win: Window,
    cap: f64,
    area: f64,
    initial: Flux,
}

impl<'a> Prepared<'a> {
    pub fn new(d: &'a Winding) -> Result<Self> {
        let win = Window::new(d)?;
        let mat = Material::at(d, d.ambient_c)?;
        let cap = cap_fem::winding(d, &win)?;
        let area = (win.outer - win.inner) * 2. * win.half;
        let initial = win.field(d, &mat, area)?;
        Ok(Self {
            design: d,
            win,
            cap,
            area,
            initial,
        })
    }

    pub fn at(
        &self,
        freq_hz: f64,
        ambient_c: f64,
        worst_case_core_loss: bool,
    ) -> Result<WoundResult> {
        let d = &Winding {
            freq_hz,
            ambient_c,
            worst_case_core_loss,
            ..self.design.clone()
        };
        let (win, area, cap) = (&self.win, self.area, self.cap);
        let length = PI * (win.inner + win.outer) * d.turns as f64;
        let strands = d.strands as f64;
        let diam = d.strand_diam_mm * 1e-3;
        let omega = TAU * d.freq_hz;
        let mut temp = d.ambient_c;
        for iteration in 1..=20 {
            let mat = Material::at(d, temp)?;
            let updated;
            let flux = if temp == self.design.ambient_c || win.core.is_none() {
                &self.initial
            } else {
                updated = win.field(d, &mat, area)?;
                &updated
            };
            let rho = sigma(temp).recip();
            let r_dc_ohm = rho * length / (strands * PI * 0.25 * diam * diam);
            let (fr, gr) = strand_factors(diam, d.freq_hz, temp)?;
            let internal = (1. - 1. / strands) / (2. * PI * PI * win.bundle.powi(2));
            let prox = 4.
                * PI
                * rho
                * gr
                * strands
                * (d.turns as f64 * flux.h2 / area + length * internal);
            let r_ac_cu_ohm = r_dc_ohm * fr + prox;
            let x = omega * flux.l;
            let current = d.v_ac_rms_v / x;
            let r_core_ohm = if let Some(c) = win.core {
                mat.resistance(c, d, flux, current)?
            } else {
                0.
            };
            let r_diel_ohm = x * x * omega * cap * d.tan_delta_ins;
            let r = r_ac_cu_ohm + r_core_ohm + r_diel_ohm;
            let resonant = srf(flux.l, cap, r)?;
            if resonant <= d.freq_hz {
                return Err("winding at or above resonance");
            }
            let new = d.ambient_c + win.core.map_or(38., |c| c.thermal) * current.powi(2) * r;
            if !new.is_finite() || new >= 180. {
                return Err("thermal runaway");
            }
            let residual = (new - temp).abs();
            if residual < 0.05 {
                let q = x / r;
                let q_eff = q * (1. - (d.freq_hz / resonant).powi(2));
                if !positive(q_eff) {
                    return Err("invalid winding Q");
                }
                return Ok(WoundResult {
                    l_h: flux.l,
                    r_dc_ohm,
                    r_ac_cu_ohm,
                    r_core_ohm,
                    r_diel_ohm,
                    r_ac_ohm: r,
                    c_p_f: cap,
                    f_srf_hz: resonant,
                    q_winding: q,
                    q_eff,
                    delta_t_k: new - d.ambient_c,
                });
            }
            temp = if iteration >= 3 && residual > 1. && win.core.is_some() {
                0.65 * new + 0.35 * temp
            } else {
                new
            };
        }
        Err("temperature failed to converge")
    }
}
