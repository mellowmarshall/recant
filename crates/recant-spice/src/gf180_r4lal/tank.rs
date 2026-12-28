#![doc = "Series-Foster two-harmonic LC tank specifications and synthesis."]

use std::f64::consts::PI;

use super::Gf180Error;
use super::spec::R4lalSpec;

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

    #[doc = "Validate physical bounds on tank and sustainer parameters."]
    pub fn validate(&self, freq_hz: f64) -> Result<(), Gf180Error> {
        let pos = [
            ("inductor_q", self.inductor_q, 10.0, 500.0),
            ("pad_cap_f", self.pad_cap_f, 0.1e-12, 50.0e-12),
            ("split_cap_f", self.split_cap_f, 0.5e-9, 1.0e-6),
            ("split_res_ohm", self.split_res_ohm, 10.0e3, 100.0e6),
            ("sustainer_wn_um", self.sustainer_wn_um, 1.0, 50.0),
            ("pulse_width_s", self.pulse_width_s, 5.0e-9, 0.2 / freq_hz),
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
    #[doc = "Trap branch capacitance C3t in farads (resonant with L3 at 2*f0)."]
    pub c3t_f: f64,
}

#[doc = "Synthesize the four per-phase Series-Foster passive tanks for a validated R4LAL specification."]
pub fn synthesize_tanks(spec: &R4lalSpec, tank: TankSpec) -> Result<[PhaseTank; 4], Gf180Error> {
    spec.validate()?;
    tank.validate(spec.freq_hz)?;
    let (c1_1x, c3_1x) = spec.topology.calibrated_phase_caps_f();
    let w = 2.0 * PI * spec.freq_hz;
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
        let b1 = 1.0 / (w * c1);
        let b2 = 1.0 / (3.0 * w * c3);
        let wl3 = (3.0 * b1 - b2) / 6.4;
        let wl1 = b1 - (4.0 / 3.0) * wl3;
        let l1_nom = wl1 / w;
        let l3_nom = wl3 / w;
        if l1_nom <= 0.0 || l3_nom <= 0.0 {
            return Err(Gf180Error::InvalidParameter("tank synthesis"));
        }
        let scale = 1.0 + tank.l_perturb_frac;
        if let Some(srf) = tank.rf_srf_hz {
            let w_srf = 2.0 * PI * srf;
            let ratio_sq = (spec.freq_hz / srf).powi(2);
            let l1 = l1_nom * (1.0 - ratio_sq) * scale;
            let l3 = l3_nom * (1.0 - ratio_sq) * scale;
            let cpar1 = 1.0 / (w_srf * w_srf * l1_nom);
            let c3t = 1.0 / (4.0 * w * w * (l3_nom * (1.0 - ratio_sq)));
            let r1 = (w * l1) / (2.0 * tank.inductor_q);
            let rp1 = 2.0 * tank.inductor_q * (w * l1);
            let r3 = (w * l3) / (2.0 * tank.inductor_q);
            let rp3 = 2.0 * tank.inductor_q * (w * l3);
            out[k] = PhaseTank {
                l1_h: l1,
                r1_ohm: r1,
                rp1_ohm: Some(rp1),
                cpar1_f: Some(cpar1),
                l3_h: l3,
                r3_ohm: r3,
                rp3_ohm: Some(rp3),
                c3t_f: c3t,
            };
        } else {
            let l1 = l1_nom * scale;
            let l3 = l3_nom * scale;
            let c3t = 1.0 / (4.0 * w * w * l3_nom);
            out[k] = PhaseTank {
                l1_h: l1,
                r1_ohm: w * l1 / tank.inductor_q,
                rp1_ohm: None,
                cpar1_f: None,
                l3_h: l3,
                r3_ohm: 2.0 * w * l3 / tank.inductor_q,
                rp3_ohm: None,
                c3t_f: c3t,
            };
        }
    }
    Ok(out)
}
