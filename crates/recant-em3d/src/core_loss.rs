use crate::{MU0, Result, Winding};
use std::f64::consts::PI;

#[derive(Clone, Copy)]
pub(crate) struct Core {
    pub post: f64,
    pub window: f64,
    pub outer: f64,
    pub h: f64,
    pub total: f64,
    pub wall: f64,
    pub path: f64,
    pub area: f64,
    pub thermal: f64,
    pub fill: f64,
    pub gap: f64,
}

impl Core {
    pub fn get(name: &str) -> Result<Option<Self>> {
        let [
            post,
            window,
            outer,
            h,
            total,
            wall,
            path,
            area,
            thermal,
            fill,
            gap,
        ] = match name {
            "RM6I" => [3.2, 6.2, 7.45, 8., 12.4, 0.8, 29.2, 37., 46., 0.575, 1.6],
            "RM8I" => [
                4.275, 8.5, 10.1, 10.8, 16.4, 0.95, 38.4, 63., 31., 0.590, 2.2,
            ],
            "RM10I" => [
                5.45, 10.6, 12.45, 12.4, 18.6, 1.05, 44.6, 96.6, 24., 0.560, 2.8,
            ],
            "AIR_SOLENOID" => return Ok(None),
            _ => return Err("unknown core"),
        };
        Ok(Some(Self {
            post: post * 1e-3,
            window: window * 1e-3,
            outer: outer * 1e-3,
            h: h * 1e-3,
            total: total * 1e-3,
            wall: wall * 1e-3,
            path: path * 1e-3,
            area: area * 1e-6,
            thermal,
            fill,
            gap,
        }))
    }
}

pub(crate) struct Material {
    pub mu: f64,
    tan_per_mu: f64,
    resistivity: f64,
    steinmetz: f64,
    pub beta: f64,
    saturation: f64,
}

impl Material {
    pub fn at(d: &Winding, temp: f64) -> Result<Self> {
        let [
            mu,
            nom,
            worst,
            three,
            ten,
            resistivity,
            cm,
            alpha,
            beta,
            opt,
            quad,
            tc,
            saturation,
        ] = match d.material.as_str() {
            "fair_rite_67" => [
                40., 180., 180., 95., 50., 1e6, 2.4e-5, 1.65, 2.45, 40., 1.2e-5, 8e-4, 0.23,
            ],
            "ferroxcube_4c65" => [
                125., 65., 80., 80., 130., 1e5, 1.5e-5, 1.70, 2.50, 50., 1.5e-5, 6e-4, 0.38,
            ],
            "ferroxcube_3f4" => [
                900., 45., 60., 140., 420., 10., 3.08e-9, 2.88, 2.40, 95., 1.6e-4, 2e-3, 0.41,
            ],
            "air" if d.core == "AIR_SOLENOID" => {
                [1., 0., 0., 0., 0., 1e18, 0., 1., 2., 25., 0., 0., 10.]
            }
            _ => return Err("unknown or incompatible material"),
        };
        let base = if d.worst_case_core_loss { worst } else { nom };
        let f = (d.freq_hz * 1e-6).max(0.1);
        let loss = if base == 0. {
            0.
        } else if f <= 1. {
            base * f.powf(0.45)
        } else if f <= 3. {
            base * (three / base).powf(f.ln() / 3f64.ln())
        } else {
            three * (ten / three).powf((f / 3.).ln() / (10f64 / 3.).ln())
        };
        let scale = 1. + quad * (temp - opt).powi(2);
        Ok(Self {
            mu: (mu * (1. + tc * (temp - 25.))).max(1.),
            tan_per_mu: loss * 1e-6 * scale,
            resistivity,
            steinmetz: cm * d.freq_hz.powf(alpha) * scale,
            beta,
            saturation,
        })
    }

    pub fn resistance(&self, core: Core, d: &Winding, flux: &Flux, current: f64) -> Result<f64> {
        let w = 2. * PI * d.freq_hz;
        let mu_eff = flux.l * core.path / (MU0 * (d.turns as f64).powi(2) * core.area);
        let linear = w * flux.l * mu_eff * self.tan_per_mu;
        let peak = current * 2f64.sqrt();
        if peak * flux.max_b >= self.saturation {
            return Err("core saturation");
        }
        if peak * flux.max_b <= 1e-6 {
            return Ok(linear);
        }
        let p = self.steinmetz * flux.beta_integral * peak.powf(self.beta)
            + w * w * peak * peak * core.area * flux.b2 / (16. * PI * self.resistivity);
        Ok(linear.max(p / current.powi(2)))
    }
}

#[derive(Default)]
pub(crate) struct Flux {
    pub l: f64,
    pub h2: f64,
    pub b2: f64,
    pub max_b: f64,
    pub beta_integral: f64,
}
