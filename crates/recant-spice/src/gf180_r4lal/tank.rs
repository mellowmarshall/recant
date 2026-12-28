#![doc = "Series-Foster two-harmonic LC tank specifications and exact lossy synthesis."]

use std::f64::consts::PI;

use super::Gf180Error;
use super::spec::R4lalSpec;

#[doc = "Rise/fall edge time used for sustainer gate command PWL pulses at freq_hz."]
pub fn pulse_edge_s(freq_hz: f64) -> f64 {
    (5.0e-9 / (freq_hz / 1.0e6)).clamp(1.0e-9, 10.0e-9)
}

#[doc = "Series-Foster two-harmonic LC tank and all-transistor sustainer parameters."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TankSpec {
    #[doc = "Nominal inductor quality factor Q (R1 = w0*L1/Q, R3 = 2*w0*L3/Q unless rf_srf_hz is set)."]
    pub inductor_q: f64,
    #[doc = "Optional finite self-resonant frequency in Hz for RF toroid parasitic capacitance and parallel core loss."]
    pub rf_srf_hz: Option<f64>,
    #[doc = "Bondpad capacitance per clock phase in farads (4 pF nominal)."]
    pub pad_cap_f: f64,
    #[doc = "Each half of the symmetric split star divider capacitance in farads (4.7 nF nominal)."]
    pub split_cap_f: f64,
    #[doc = "Each half of the symmetric split star divider bias resistor in ohms (1 MOhm nominal)."]
    pub split_res_ohm: f64,
    #[doc = "Sustainer NMOS width in um (PMOS uses 2x this width)."]
    pub sustainer_wn_um: f64,
    #[doc = "Sustainer flat pulse duration in seconds (40 ns nominal at 1 MHz)."]
    pub pulse_width_s: f64,
    #[doc = "Symmetric shoulder pulse offset angle from peak/trough in degrees (35 deg nominal)."]
    pub shoulder_deg: f64,
    #[doc = "Optional uniform inductor perturbation factor in [-0.10, 0.10] for detuning sensitivity."]
    pub l_perturb_frac: f64,
}

impl TankSpec {
    #[doc = "Nominal 1 MHz Q=80 single-battery split-divider tank spec verified across cold startup and PVT."]
    pub fn nominal_q80() -> Self {
        Self {
            inductor_q: 80.0,
            rf_srf_hz: None,
            pad_cap_f: 4.0e-12,
            split_cap_f: 4.7e-9,
            split_res_ohm: 1.0e6,
            sustainer_wn_um: 6.0,
            pulse_width_s: 40.0e-9,
            shoulder_deg: 35.0,
            l_perturb_frac: 0.0,
        }
    }

    #[doc = "Nominal Q=50 tank spec with wider sustainer switch and pulse duration."]
    pub fn nominal_q50() -> Self {
        Self {
            inductor_q: 50.0,
            sustainer_wn_um: 8.0,
            pulse_width_s: 50.0e-9,
            ..Self::nominal_q80()
        }
    }

    #[doc = "Validate physical bounds and cross-polarity non-overlap on tank and sustainer parameters."]
    pub fn validate(&self, freq_hz: f64) -> Result<(), Gf180Error> {
        let period = 1.0 / freq_hz;
        let pos = [
            ("inductor_q", self.inductor_q, 10.0, 500.0),
            ("pad_cap_f", self.pad_cap_f, 0.1e-12, 50.0e-12),
            ("split_cap_f", self.split_cap_f, 0.5e-9, 1.0e-6),
            ("split_res_ohm", self.split_res_ohm, 10.0e3, 100.0e6),
            ("sustainer_wn_um", self.sustainer_wn_um, 1.0, 50.0),
            ("pulse_width_s", self.pulse_width_s, 5.0e-9, 0.2 * period),
            ("shoulder_deg", self.shoulder_deg, 0.0, 60.0),
        ];
        for (name, val, lo, hi) in pos {
            if !val.is_finite() || val < lo || val > hi {
                return Err(Gf180Error::InvalidParameter(name));
            }
        }
        if !self.l_perturb_frac.is_finite() || self.l_perturb_frac.abs() > 0.10 {
            return Err(Gf180Error::InvalidParameter("l_perturb_frac"));
        }
        let tr = pulse_edge_s(freq_hz);
        let eff_shoulder = if self.shoulder_deg > 0.5 {
            self.shoulder_deg
        } else {
            0.0
        };
        let min_opp_sep = period * (0.5 - 2.0 * eff_shoulder / 360.0);
        if self.pulse_width_s + 4.0 * tr >= min_opp_sep {
            return Err(Gf180Error::InvalidParameter("sustainer pulse overlap"));
        }
        if let Some(srf) = self.rf_srf_hz
            && (!srf.is_finite() || srf <= 3.5 * freq_hz || srf > 500.0e6)
        {
            return Err(Gf180Error::InvalidParameter("rf_srf_hz"));
        }
        Ok(())
    }
}

#[doc = "Synthesized Series-Foster two-harmonic passive network values for one clock phase."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhaseTank {
    #[doc = "Series fundamental inductor L1 in henries."]
    pub l1_h: f64,
    #[doc = "Series resistance of L1 in ohms."]
    pub r1_ohm: f64,
    #[doc = "Optional parallel core-loss resistance across L1 in ohms."]
    pub rp1_ohm: Option<f64>,
    #[doc = "Optional parasitic self-capacitance across L1 in farads."]
    pub cpar1_f: Option<f64>,
    #[doc = "Trap branch inductor L3 in henries."]
    pub l3_h: f64,
    #[doc = "Series resistance of L3 in ohms."]
    pub r3_ohm: f64,
    #[doc = "Optional parallel core-loss resistance across L3 in ohms."]
    pub rp3_ohm: Option<f64>,
    #[doc = "Total trap branch capacitance C3t in farads (resonant with L3 at 2*f0)."]
    pub c3t_f: f64,
}

fn branch_reactance(a: f64, r: f64, l: f64, rp: Option<f64>, c: Option<f64>) -> f64 {
    let denom = r * r + (a * l) * (a * l);
    let g = r / denom + rp.map_or(0.0, |v| 1.0 / v);
    let b = c.map_or(0.0, |v| a * v) - (a * l) / denom;
    -b / (g * g + b * b)
}

impl PhaseTank {
    #[doc = "Total imaginary impedance Im(Z1(f) + Z3(f)) of the emitted two-branch network in ohms."]
    pub fn reactance_ohm(&self, freq_hz: f64) -> f64 {
        let a = 2.0 * PI * freq_hz;
        branch_reactance(a, self.r1_ohm, self.l1_h, self.rp1_ohm, self.cpar1_f)
            + branch_reactance(a, self.r3_ohm, self.l3_h, self.rp3_ohm, Some(self.c3t_f))
    }
}

fn build_nominal_phase(l1: f64, l3: f64, w: f64, tank: TankSpec) -> PhaseTank {
    let c3t = 1.0 / (4.0 * w * w * l3);
    if let Some(srf) = tank.rf_srf_hz {
        let w_srf = 2.0 * PI * srf;
        let cpar1 = 1.0 / (w_srf * w_srf * l1);
        let r1 = (w * l1) / (2.0 * tank.inductor_q);
        let rp1 = 2.0 * tank.inductor_q * (w * l1);
        let r3 = (w * l3) / tank.inductor_q;
        let rp3 = 4.0 * tank.inductor_q * (w * l3);
        PhaseTank {
            l1_h: l1,
            r1_ohm: r1,
            rp1_ohm: Some(rp1),
            cpar1_f: Some(cpar1),
            l3_h: l3,
            r3_ohm: r3,
            rp3_ohm: Some(rp3),
            c3t_f: c3t,
        }
    } else {
        PhaseTank {
            l1_h: l1,
            r1_ohm: w * l1 / tank.inductor_q,
            rp1_ohm: None,
            cpar1_f: None,
            l3_h: l3,
            r3_ohm: 2.0 * w * l3 / tank.inductor_q,
            rp3_ohm: None,
            c3t_f: c3t,
        }
    }
}

fn solve_phase(freq_hz: f64, c1: f64, c3: f64, tank: TankSpec) -> Result<PhaseTank, Gf180Error> {
    let w = 2.0 * PI * freq_hz;
    let b1 = 1.0 / (w * c1);
    let b3 = 1.0 / (3.0 * w * c3);
    let (a1, a3) = match tank.rf_srf_hz {
        Some(srf) => {
            let r2 = (freq_hz / srf).powi(2);
            (1.0 / (1.0 - r2), 3.0 / (1.0 - 9.0 * r2))
        }
        None => (1.0, 3.0),
    };
    let u0 = (1.8 * b1 + b3) / (1.8 * a1 + a3);
    let v0 = 0.75 * (b1 - a1 * u0);
    if !u0.is_finite() || !v0.is_finite() || u0 <= 0.0 || v0 <= 0.0 {
        return Err(Gf180Error::InvalidParameter("tank synthesis"));
    }
    let mut l1 = u0 / w;
    let mut l3 = v0 / w;

    for _ in 0..8 {
        let cur = build_nominal_phase(l1, l3, w, tank);
        let f1 = cur.reactance_ohm(freq_hz) - b1;
        let f2 = cur.reactance_ohm(3.0 * freq_hz) - b3;
        if (f1 / b1).abs() < 1e-11 && (f2 / b3).abs() < 1e-11 {
            break;
        }
        let d1 = l1 * 1e-6;
        let d3 = l3 * 1e-6;
        let p1 = build_nominal_phase(l1 + d1, l3, w, tank);
        let p3 = build_nominal_phase(l1, l3 + d3, w, tank);
        let j11 = (p1.reactance_ohm(freq_hz) - b1 - f1) / d1;
        let j21 = (p1.reactance_ohm(3.0 * freq_hz) - b3 - f2) / d1;
        let j12 = (p3.reactance_ohm(freq_hz) - b1 - f1) / d3;
        let j22 = (p3.reactance_ohm(3.0 * freq_hz) - b3 - f2) / d3;
        let det = j11 * j22 - j12 * j21;
        if !det.is_finite() || det.abs() < 1e-30 {
            return Err(Gf180Error::InvalidParameter("tank synthesis"));
        }
        let step1 = (f1 * j22 - f2 * j12) / det;
        let step3 = (j11 * f2 - j21 * f1) / det;
        l1 -= step1;
        l3 -= step3;
        if !l1.is_finite() || !l3.is_finite() || l1 <= 0.0 || l3 <= 0.0 {
            return Err(Gf180Error::InvalidParameter("tank synthesis"));
        }
    }

    let nom = build_nominal_phase(l1, l3, w, tank);
    if (nom.reactance_ohm(freq_hz) * w * c1 - 1.0).abs() > 1e-4
        || (nom.reactance_ohm(3.0 * freq_hz) * 3.0 * w * c3 - 1.0).abs() > 1e-4
    {
        return Err(Gf180Error::InvalidParameter("tank synthesis"));
    }

    let scale = 1.0 + tank.l_perturb_frac;
    let l1_out = nom.l1_h * scale;
    let l3_out = nom.l3_h * scale;
    if let Some(_srf) = tank.rf_srf_hz {
        Ok(PhaseTank {
            l1_h: l1_out,
            r1_ohm: (w * l1_out) / (2.0 * tank.inductor_q),
            rp1_ohm: Some(2.0 * tank.inductor_q * (w * l1_out)),
            cpar1_f: nom.cpar1_f,
            l3_h: l3_out,
            r3_ohm: (w * l3_out) / tank.inductor_q,
            rp3_ohm: Some(4.0 * tank.inductor_q * (w * l3_out)),
            c3t_f: nom.c3t_f,
        })
    } else {
        Ok(PhaseTank {
            l1_h: l1_out,
            r1_ohm: w * l1_out / tank.inductor_q,
            rp1_ohm: None,
            cpar1_f: None,
            l3_h: l3_out,
            r3_ohm: 2.0 * w * l3_out / tank.inductor_q,
            rp3_ohm: None,
            c3t_f: nom.c3t_f,
        })
    }
}

#[doc = "Synthesize the four per-phase Series-Foster passive tanks for a validated R4LAL specification."]
pub fn synthesize_tanks(spec: &R4lalSpec, tank: TankSpec) -> Result<[PhaseTank; 4], Gf180Error> {
    spec.validate()?;
    tank.validate(spec.freq_hz)?;
    let (c1_1x, c3_1x) = spec.topology.calibrated_phase_caps_f();
    let m = spec.rings as f64;
    let mut out = [PhaseTank {
        l1_h: 0.0,
        r1_ohm: 0.0,
        rp1_ohm: None,
        cpar1_f: None,
        l3_h: 0.0,
        r3_ohm: 0.0,
        rp3_ohm: None,
        c3t_f: 0.0,
    }; 4];
    for k in 0..4 {
        let c1 = m * c1_1x[k] + tank.pad_cap_f;
        let c3 = m * c3_1x[k] + tank.pad_cap_f;
        out[k] = solve_phase(spec.freq_hz, c1, c3, tank)?;
    }
    Ok(out)
}
