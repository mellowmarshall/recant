use crate::dvfs::model::{
    derived_rc_scale, leakage_multiplier, process_leak_scale, process_rc_scale,
};
use crate::dvfs::{ProcessCorner, STAGE2_ANCHOR_VDD_V};

/// Independent innovation order. A main effect includes its downstream couplings.
pub const FACTORS: [&str; 6] = [
    "process_sigma",
    "vdd_scale",
    "temp_c",
    "eta_clock",
    "optical_loss_db",
    "link_parasitic_scale",
];

/// Physical state shared by every island, link and competing fabric in a draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    /// Slow (-3) through typical (0) to fast (+3).
    pub process_sigma: f64,
    /// Supply relative to 0.70 V.
    pub vdd_scale: f64,
    /// Junction temperature in degrees Celsius.
    pub temp_c: f64,
    /// Fraction of delivered clock energy recovered.
    pub eta_clock: f64,
    /// Excess optical insertion loss in dB, also driving wall-plug degradation.
    pub optical_loss_db: f64,
    /// Interconnect capacitance and impedance multiplier.
    pub link_parasitic_scale: f64,
}

impl Default for Corner {
    fn default() -> Self {
        Self::from_values([0.0, 1.0, 25.0, 0.977, 0.0, 1.0])
    }
}

impl Corner {
    /// Coordinates in the order of [FACTORS].
    pub const fn values(self) -> [f64; 6] {
        [
            self.process_sigma,
            self.vdd_scale,
            self.temp_c,
            self.eta_clock,
            self.optical_loss_db,
            self.link_parasitic_scale,
        ]
    }

    /// Construct a state for validation or replay.
    pub const fn from_values(v: [f64; 6]) -> Self {
        Self {
            process_sigma: v[0],
            vdd_scale: v[1],
            temp_c: v[2],
            eta_clock: v[3],
            optical_loss_db: v[4],
            link_parasitic_scale: v[5],
        }
    }

    /// Reject non-finite values and extrapolation outside the physical model.
    pub fn validate(self) -> Result<(), String> {
        let limits = Space::default();
        let lo = limits.lo.values();
        let hi = limits.hi.values();
        for (i, x) in self.values().into_iter().enumerate() {
            if !(lo[i]..=hi[i]).contains(&x) {
                return Err(format!("{} outside [{}, {}]", FACTORS[i], lo[i], hi[i]));
            }
        }
        Ok(())
    }
}

/// Physical box. Equal bounds freeze a factor and remove its outgoing variation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    /// Lower physical endpoints.
    pub lo: Corner,
    /// Upper physical endpoints.
    pub hi: Corner,
}

impl Default for Space {
    fn default() -> Self {
        Self {
            lo: Corner::from_values([-3.0, 0.9, 25.0, 0.9455, 0.0, 0.75]),
            hi: Corner::from_values([3.0, 1.1, 125.0, 0.99122, 3.0, 1.25]),
        }
    }
}

impl Space {
    /// Validate both endpoints and each interval.
    pub fn validate(self) -> Result<(), String> {
        self.lo.validate()?;
        self.hi.validate()?;
        for (i, (lo, hi)) in self
            .lo
            .values()
            .into_iter()
            .zip(self.hi.values())
            .enumerate()
        {
            if lo > hi {
                return Err(format!("inverted {} bounds", FACTORS[i]));
            }
        }
        Ok(())
    }

    /// [I] UNCALIBRATED triangular mapping from independent uniform innovations.
    /// Heat follows process and supply (10% each). Heat depresses recovery and
    /// raises insertion loss (20% each). Process drives 20% of parasitic drift.
    /// Fixed parents contribute the midpoint. Marginals need not be uniform.
    pub fn draw(self, unit: [f64; 6]) -> Result<Corner, String> {
        self.validate()?;
        if !unit.iter().all(|x| (0.0..=1.0).contains(x)) {
            return Err("expected six unit coordinates".into());
        }
        Ok(self.map(unit))
    }

    pub(super) fn map(self, mut u: [f64; 6]) -> Corner {
        let (lo, hi) = (self.lo.values(), self.hi.values());
        let parent = |i: usize, x: f64| if lo[i] == hi[i] { 0.5 } else { x };
        let process = parent(0, u[0]);
        u[2] = 0.8 * u[2] + 0.1 * process + 0.1 * parent(1, u[1]);
        let heat = parent(2, u[2]);
        u[3] = 0.8 * u[3] + 0.2 * (1.0 - heat);
        u[4] = 0.8 * u[4] + 0.2 * heat;
        u[5] = 0.8 * u[5] + 0.2 * process;
        Corner::from_values(std::array::from_fn(|i| {
            (lo[i] + (hi[i] - lo[i]) * u[i]).clamp(lo[i], hi[i])
        }))
    }

    pub(super) fn vertex(self, mask: usize) -> Corner {
        let (lo, hi) = (self.lo.values(), self.hi.values());
        Corner::from_values(std::array::from_fn(|i| {
            if mask & (1 << i) == 0 { lo[i] } else { hi[i] }
        }))
    }
}

pub(super) struct Scales {
    pub switched: f64,
    pub rc: f64,
    pub leakage: f64,
    pub recovery: f64,
    pub resistance: f64,
    pub laser: f64,
    pub heater_mw: f64,
    pub parasitic: f64,
}

impl Scales {
    /// [I] UNCALIBRATED. Use the DVFS alpha-power, mobility and leakage laws.
    /// Interpolate process RC linearly and leakage logarithmically. Copper R
    /// rises 0.39%/K. The WDM bank draws an extra 2 µW/K for ring tuning.
    /// Each dB adds 2% to inverse laser efficiency in addition to launch loss.
    pub fn new(p: Corner, wall_plug: f64) -> Self {
        let z = p.process_sigma;
        let end = if z < 0.0 {
            ProcessCorner::Ss
        } else {
            ProcessCorner::Ff
        };
        let fraction = z.abs() / 3.0;
        let v = STAGE2_ANCHOR_VDD_V * p.vdd_scale;
        let t = 273.15 + p.temp_c;
        let dt = p.temp_c - 25.0;
        Self {
            switched: (1.0 + 0.02 * z) * p.vdd_scale.powi(2),
            rc: (1.0 + fraction * (process_rc_scale(end) - 1.0))
                * derived_rc_scale(ProcessCorner::Tt, v, t),
            leakage: process_leak_scale(end).powf(fraction)
                * leakage_multiplier(ProcessCorner::Tt, v, t),
            recovery: p.eta_clock,
            resistance: 1.0 + 0.0039 * dt,
            laser: 10.0_f64.powf(p.optical_loss_db / 10.0) * (1.0 + 0.02 * p.optical_loss_db)
                / wall_plug,
            heater_mw: 0.002 * dt,
            parasitic: p.link_parasitic_scale,
        }
    }
}
