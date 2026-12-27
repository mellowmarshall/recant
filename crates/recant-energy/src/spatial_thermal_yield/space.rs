use recant_sim::spatial_cosim::{LinkKind, SpatialSimTopology};
use recant_sim::wdm_link::WdmConfig;

/// Independent innovation order for the [I] UNCALIBRATED physical model.
pub const FACTORS: [&str; 5] = [
    "t_amb_c",
    "leakage_scale",
    "clock_loss_scale",
    "optical_loss_scale",
    "hybrid_via_scale",
];

/// Shared process and environment for the entire topology.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    /// Sink temperature in degrees Celsius.
    pub t_amb_c: f64,
    /// Reference leakage multiplier.
    pub leakage_scale: f64,
    /// Switched rail capacitance multiplier at fixed workload frequency.
    pub clock_loss_scale: f64,
    /// WDM route loss and pump inefficiency multiplier.
    pub optical_loss_scale: f64,
    /// Multiplier on parallel Cu pads and TSVs.
    pub hybrid_via_scale: f64,
}

impl Default for Corner {
    fn default() -> Self {
        Self::from_values([25.0, 1.0, 1.0, 1.0, 1.0])
    }
}

impl Corner {
    /// Construct a physical point in [FACTORS] order.
    pub const fn from_values(x: [f64; 5]) -> Self {
        Self {
            t_amb_c: x[0],
            leakage_scale: x[1],
            clock_loss_scale: x[2],
            optical_loss_scale: x[3],
            hybrid_via_scale: x[4],
        }
    }

    /// Replay coordinates in [FACTORS] order.
    pub const fn values(self) -> [f64; 5] {
        [
            self.t_amb_c,
            self.leakage_scale,
            self.clock_loss_scale,
            self.optical_loss_scale,
            self.hybrid_via_scale,
        ]
    }

    /// Reject extrapolation beyond the [I] UNCALIBRATED model domain.
    pub fn validate(self) -> Result<(), String> {
        let domain = Space::default();
        let (lo, hi) = (domain.lo.values(), domain.hi.values());
        for (i, x) in self.values().into_iter().enumerate() {
            if !(lo[i]..=hi[i]).contains(&x) {
                return Err(format!("{} outside [{}, {}]", FACTORS[i], lo[i], hi[i]));
            }
        }
        Ok(())
    }

    /// Apply a validated point without changing the reference topology.
    pub fn perturb(self, base: &SpatialSimTopology) -> Result<SpatialSimTopology, String> {
        base.validate()?;
        self.validate()?;
        let (trial, _) = self.apply(base)?;
        trial.validate()?;
        Ok(trial)
    }

    /// Preserve traffic and the trim temperature. Integer features round to
    /// the nearest physical count. The solver already charges the nominal
    /// pump. Below nominal loss it retains that efficiency ceiling. Above
    /// nominal, efficiency falls as 1/scale at constant optical launch.
    pub(super) fn apply(
        self,
        base: &SpatialSimTopology,
    ) -> Result<(SpatialSimTopology, f64), String> {
        let mut trial = base.clone();
        trial.config.ambient_c = self.t_amb_c;
        for node in &mut trial.islands {
            node.leak_ref_w *= self.leakage_scale;
            node.capacitance_f *= self.clock_loss_scale;
        }
        let mut extra_w = 0.0;
        for link in &mut trial.links {
            match link.kind {
                LinkKind::HybridBond => {
                    link.tsvs = scale_count(link.tsvs, self.hybrid_via_scale)?;
                    link.cu_bumps = scale_count(link.cu_bumps, self.hybrid_via_scale)?;
                }
                LinkKind::OpticalWdm => {
                    let loss = self.optical_loss_scale;
                    link.length_um *= loss;
                    link.bends = scale_count(link.bends, loss)?;
                    link.crossings = scale_count(link.crossings, loss)?;
                    let laser = WdmConfig::default();
                    let pump = laser.p_pump_opt_w / laser.wall_plug_eff;
                    let penalty = pump * (loss - 1.0).max(0.0);
                    let tx = trial
                        .islands
                        .iter_mut()
                        .find(|a| a.id == link.src)
                        .ok_or("missing WDM source")?;
                    tx.fixed_w += penalty;
                    extra_w += penalty;
                }
                LinkKind::SyncWire | LinkKind::SerDes => {}
            }
        }
        Ok((trial, extra_w))
    }
}

fn scale_count(n: u32, scale: f64) -> Result<u32, String> {
    let count = (f64::from(n) * scale).round();
    if count > f64::from(u32::MAX) {
        return Err("physical feature count overflow".into());
    }
    Ok(count as u32)
}

/// [I] UNCALIBRATED bounds. Equal endpoints freeze that axis.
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
            lo: Corner::from_values([20.0, 0.5, 0.85, 0.85, 0.70]),
            hi: Corner::from_values([65.0, 2.5, 1.25, 1.35, 1.30]),
        }
    }
}

impl Space {
    /// Check all bounds before sampling.
    pub fn validate(self) -> Result<(), String> {
        self.lo.validate()?;
        self.hi.validate()?;
        for (i, (a, b)) in self
            .lo
            .values()
            .into_iter()
            .zip(self.hi.values())
            .enumerate()
        {
            if a > b {
                return Err(format!("inverted {} bounds", FACTORS[i]));
            }
        }
        Ok(())
    }

    /// [I] UNCALIBRATED shared process drift contributes 20% of the clock
    /// innovation and ambient contributes 20% of optical loss. Fixed parents
    /// contribute their midpoint. The resulting marginals need not be uniform.
    pub fn draw(self, unit: [f64; 5]) -> Result<Corner, String> {
        self.validate()?;
        if !unit.iter().all(|x| (0.0..=1.0).contains(x)) {
            return Err("expected five unit coordinates".into());
        }
        Ok(self.map(unit))
    }

    pub(super) fn map(self, mut u: [f64; 5]) -> Corner {
        let (lo, hi) = (self.lo.values(), self.hi.values());
        let parent = |i: usize| if lo[i] == hi[i] { 0.5 } else { u[i] };
        let (ambient, process) = (parent(0), parent(1));
        u[2] = 0.8 * u[2] + 0.2 * process;
        u[3] = 0.8 * u[3] + 0.2 * ambient;
        Corner::from_values(std::array::from_fn(|i| {
            (lo[i] + (hi[i] - lo[i]) * u[i]).clamp(lo[i], hi[i])
        }))
    }
}
