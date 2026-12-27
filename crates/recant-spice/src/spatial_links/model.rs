use recant_energy::spatial_yield::fabric::Fabric;

use super::{LinkSignoffError, MAX_CYCLES, MAX_SEGMENTS};

#[doc = "Edition 2028 physical link types."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkFabric {
    #[doc = "On-chip metal driven by a recoverable trapezoidal ramp."]
    Wire,
    #[doc = "Vertical copper connection with pad capacitance and via inductance."]
    HybridBond,
    #[doc = "Terminated differential electrical lane."]
    SerDes,
    #[doc = "One modulated wavelength with a photodiode and transimpedance amplifier."]
    Wdm,
}

impl LinkFabric {
    #[doc = "All four links in spatial MIR order."]
    pub const ALL: [Self; 4] = [Self::Wire, Self::HybridBond, Self::SerDes, Self::Wdm];

    pub(super) fn budget(self) -> Fabric {
        match self {
            Self::Wire => Fabric::SyncWire,
            Self::HybridBond => Fabric::HybridBond,
            Self::SerDes => Fabric::SerDes,
            Self::Wdm => Fabric::OpticalWdm,
        }
    }

    #[doc = "Stable recant-energy fabric identifier."]
    pub fn key(self) -> &'static str {
        self.budget().key()
    }

    #[doc = "One return-to-zero transfer per ramp cycle, or two alternating NRZ bits."]
    pub fn bits_per_cycle(self) -> usize {
        match self {
            Self::Wire | Self::HybridBond => 1,
            Self::SerDes | Self::Wdm => 2,
        }
    }
}

#[doc = "[I] UNCALIBRATED single-lane geometry and stimulus. Electrical line densities are per conductor."]
#[derive(Clone, Debug, PartialEq)]
pub struct LinkSpec {
    #[doc = "Unique sweep label, used only in reports."]
    pub name: String,
    #[doc = "Channel implementation."]
    pub fabric: LinkFabric,
    #[doc = "Electrical or optical path length in mm."]
    pub length_mm: f64,
    #[doc = "Series resistance in ohms per mm."]
    pub r_ohm_per_mm: f64,
    #[doc = "Hybrid and serial lane inductance in H per mm."]
    pub l_h_per_mm: f64,
    #[doc = "Electrical line capacitance in F per mm."]
    pub c_f_per_mm: f64,
    #[doc = "Driver output resistance per leg in ohms."]
    pub driver_ohm: f64,
    #[doc = "Receiver capacitance per leg including the landing pad in F."]
    pub load_f: f64,
    #[doc = "Differential termination resistance in ohms."]
    pub termination_ohm: f64,
    #[doc = "WDM modulator input capacitance in F."]
    pub modulator_f: f64,
    #[doc = "Optical power attenuation in dB per mm."]
    pub loss_db_per_mm: f64,
    #[doc = "Supply or single-ended transmitter swing in V."]
    pub vdd_v: f64,
    #[doc = "Full stimulus period in seconds."]
    pub period_s: f64,
    #[doc = "Time for each linear edge in seconds."]
    pub rise_time_s: f64,
    #[doc = "Pi sections per electrical conductor."]
    pub segments: usize,
    #[doc = "Periods to simulate. The last two form the measurement window."]
    pub sim_cycles: usize,
}

impl LinkSpec {
    #[doc = "Nominal assumptions for a single link. No silicon calibration is implied."]
    pub fn nominal(fabric: LinkFabric) -> Self {
        let mut s = Self {
            name: fabric.key().into(),
            fabric,
            length_mm: 1.0,
            r_ohm_per_mm: 60.0,
            l_h_per_mm: 250e-12,
            c_f_per_mm: 120e-15,
            driver_ohm: 18.0,
            load_f: 20e-15,
            termination_ohm: 100.0,
            modulator_f: 20e-15,
            loss_db_per_mm: 0.3,
            vdd_v: 0.7,
            period_s: 1e-9,
            rise_time_s: 250e-12,
            segments: 6,
            sim_cycles: 6,
        };
        match fabric {
            LinkFabric::Wire => {}
            LinkFabric::HybridBond => {
                s.length_mm = 0.01;
                s.r_ohm_per_mm = 10.0;
                s.l_h_per_mm = 400e-12;
                s.c_f_per_mm = 800e-15;
                s.segments = 2;
                s.period_s = 400e-12;
                s.rise_time_s = 100e-12;
            }
            LinkFabric::SerDes => {
                s.length_mm = 2.0;
                s.r_ohm_per_mm = 2.5;
                s.c_f_per_mm = 100e-15;
                s.driver_ohm = 45.0;
                s.vdd_v = 0.4;
                s.period_s = 200e-12;
                s.rise_time_s = 20e-12;
                s.segments = 8;
            }
            LinkFabric::Wdm => {
                s.length_mm = 2.0;
                s.driver_ohm = 50.0;
                s.load_f = 10e-15;
                s.period_s = 400e-12;
                s.rise_time_s = 20e-12;
                s.segments = 1;
            }
        }
        s
    }

    #[doc = "Reject nonphysical values and ranges that cannot be resolved by the bounded transient."]
    pub fn validate(&self) -> Result<(), LinkSignoffError> {
        use LinkSignoffError::InvalidParameter;
        if self.name.trim().is_empty() || self.name.len() > 128 {
            return Err(InvalidParameter("name"));
        }
        if !(1..=MAX_SEGMENTS).contains(&self.segments) {
            return Err(InvalidParameter("segments"));
        }
        if !(3..=MAX_CYCLES).contains(&self.sim_cycles) {
            return Err(InvalidParameter("sim_cycles"));
        }
        for (field, value, lo, hi) in [
            ("length_mm", self.length_mm, 1e-6, 1e3),
            ("r_ohm_per_mm", self.r_ohm_per_mm, 1e-6, 1e6),
            ("l_h_per_mm", self.l_h_per_mm, 1e-18, 1e-6),
            ("c_f_per_mm", self.c_f_per_mm, 1e-19, 1e-9),
            ("driver_ohm", self.driver_ohm, 1e-3, 1e6),
            ("load_f", self.load_f, 1e-19, 1e-9),
            ("termination_ohm", self.termination_ohm, 1e-3, 1e6),
            ("modulator_f", self.modulator_f, 1e-19, 1e-9),
            ("loss_db_per_mm", self.loss_db_per_mm, 1e-6, 100.0),
            ("vdd_v", self.vdd_v, 0.01, 5.0),
            ("period_s", self.period_s, 1e-12, 1e-6),
            (
                "rise_time_s",
                self.rise_time_s,
                self.period_s / 128.0,
                self.period_s * 0.4,
            ),
        ] {
            if !(lo..=hi).contains(&value) {
                return Err(InvalidParameter(field));
            }
        }
        if self.fabric == LinkFabric::Wdm
            && (self.length_mm * self.loss_db_per_mm > 60.0
                || self.flight_s() >= self.period_s * 0.25)
        {
            return Err(InvalidParameter("optical path"));
        }
        Ok(())
    }

    #[doc = "Start and end times in seconds of two complete cycles after warm-up."]
    pub fn window_s(&self) -> Result<(f64, f64), LinkSignoffError> {
        self.validate()?;
        Ok((
            (self.sim_cycles - 2) as f64 * self.period_s,
            self.sim_cycles as f64 * self.period_s,
        ))
    }

    #[doc = "Energy of one conventional full voltage cycle of the loaded single conductor in fJ."]
    pub fn reference_fj(&self) -> Result<f64, LinkSignoffError> {
        self.validate()?;
        Ok((self.c_f_per_mm * self.length_mm + self.load_f) * self.vdd_v.powi(2) * 1e15)
    }

    pub(super) fn flight_s(&self) -> f64 {
        self.length_mm * 13.3e-12
    }

    pub(super) fn optical_gain(&self) -> f64 {
        0.2e-3 * 10.0_f64.powf(-self.loss_db_per_mm * self.length_mm / 10.0)
    }
}
