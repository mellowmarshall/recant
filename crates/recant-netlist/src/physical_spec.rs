#![doc = "Analytical supply and loss budgets for physical target selection."]

use crate::adiabatic::AdiabaticFamily;

/// Physical clock or optical transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicalTarget {
    /// Dual-rail 2LAL with four quadrature supplies.
    Adiabatic2Lal4Phase,
    /// Retractile S2LAL pipeline with eight supplies.
    AdiabaticS2Lal8Phase,
    /// Eight spatial taps along a travelling-wave island clock.
    RtwoResonantMesh8Tap,
    /// Passive Clements mesh without active clock stages.
    OpticalMziPassive,
}

/// Drive shape at the load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    /// Evaluate, hold, recover, then idle.
    TrapezoidalAdiabatic,
    /// Equally spaced samples of a sinusoid.
    SinusoidalResonant,
    /// No power clock.
    PassiveOptical,
}

/// Assumed static parameters. Capacitances include both sides of a balanced rail pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicalTargetSpec {
    /// Physical implementation.
    pub target: PhysicalTarget,
    /// Number of physical phases, independent of the four logical tags.
    pub phase_count: usize,
    /// Clock drive.
    pub waveform: Waveform,
    /// Fraction of a period spent evaluating.
    pub eval_fraction: f64,
    /// Fraction of a period holding data.
    pub hold_fraction: f64,
    /// Fraction recovering charge. The remainder is idle.
    pub recover_fraction: f64,
    /// Maximum difference in load-induced RC delay, seconds.
    pub max_skew_s: f64,
    /// Effective supply resistance used to estimate skew, ohms.
    pub drive_resistance_ohm: f64,
    /// Inclusive bound on (maximum - minimum) / (maximum + minimum).
    pub max_phase_imbalance_ratio: f64,
    /// Inclusive capacitance limit on each supply, farads.
    pub max_phase_cap_f: f64,
    /// Farads per device in the timing model, excluding alignment buffers.
    pub unit_gate_cap_f: f64,
    /// Farads per complete alignment buffer.
    pub buffer_cap_f: f64,
    /// Fractional extra load for predicate logic.
    pub branch_predication_overhead: f64,
    /// Aggregate optical crossing loss allowance in decibels.
    pub max_crossing_loss_db: f64,
    /// Aggregate optical phase-shifter loss allowance in decibels.
    pub max_phase_shifter_loss_db: f64,
}

impl PhysicalTargetSpec {
    /// Evidence status of all presets.
    pub const PROVENANCE: &'static str = "[I] UNCALIBRATED";
    /// Model used for all reported loads.
    pub const MODEL: &'static str = "analytical_static_model";

    /// Select a preset. RTWO uses the S2LAL cell library by default.
    pub fn new(target: PhysicalTarget) -> Self {
        use PhysicalTarget::*;
        let (phase_count, waveform) = match target {
            Adiabatic2Lal4Phase => (4, Waveform::TrapezoidalAdiabatic),
            AdiabaticS2Lal8Phase => (8, Waveform::TrapezoidalAdiabatic),
            RtwoResonantMesh8Tap => (8, Waveform::SinusoidalResonant),
            OpticalMziPassive => (0, Waveform::PassiveOptical),
        };
        let active = phase_count != 0;
        let step = if active {
            1.0 / phase_count as f64
        } else {
            0.0
        };
        Self {
            target,
            phase_count,
            waveform,
            eval_fraction: step,
            hold_fraction: step,
            recover_fraction: step,
            max_skew_s: if active { 1e-8 } else { 0.0 },
            drive_resistance_ohm: if active { 10.0 } else { 0.0 },
            max_phase_imbalance_ratio: if active { 1.0 } else { 0.0 },
            max_phase_cap_f: if active { 1e-9 } else { 0.0 },
            unit_gate_cap_f: if active { 1e-15 } else { 0.0 },
            buffer_cap_f: match phase_count {
                4 => 8e-15,
                8 => 12e-15,
                _ => 0.0,
            },
            branch_predication_overhead: if active { 0.25 } else { 0.0 },
            max_crossing_loss_db: if active { 0.0 } else { 3.0 },
            max_phase_shifter_loss_db: if active { 0.0 } else { 3.0 },
        }
    }

    /// Clock or spatial tap angles in degrees, starting at zero.
    pub fn phase_angles_deg(&self) -> Result<Vec<usize>, &'static str> {
        self.validate()?;
        Ok((0..self.phase_count)
            .map(|i| 360 * i / self.phase_count)
            .collect())
    }

    /// Cell library for lowering. RTWO can also drive an existing 2LAL circuit.
    pub fn family(&self) -> Option<AdiabaticFamily> {
        use PhysicalTarget::*;
        match self.target {
            Adiabatic2Lal4Phase => Some(AdiabaticFamily::Lal2),
            AdiabaticS2Lal8Phase | RtwoResonantMesh8Tap => Some(AdiabaticFamily::S2lal),
            OpticalMziPassive => None,
        }
    }

    /// Reject inconsistent paradigms, invalid budgets and values outside the
    /// numeric range of the RC and squared-capacitance calculations.
    pub fn validate(&self) -> Result<(), &'static str> {
        let preset = Self::new(self.target);
        if self.phase_count != preset.phase_count || self.waveform != preset.waveform {
            return Err("target, phase count and waveform disagree");
        }
        let fractions = [
            self.eval_fraction,
            self.hold_fraction,
            self.recover_fraction,
        ];
        let caps = [
            self.unit_gate_cap_f,
            self.buffer_cap_f,
            self.max_phase_cap_f,
        ];
        let losses = [self.max_crossing_loss_db, self.max_phase_shifter_loss_db];
        let limits = [
            self.max_skew_s,
            self.drive_resistance_ohm,
            self.max_phase_imbalance_ratio,
            self.branch_predication_overhead,
        ];
        if fractions
            .iter()
            .chain(&caps)
            .chain(&losses)
            .chain(&limits)
            .any(|&x| !x.is_finite() || x < 0.0)
            || self.max_phase_imbalance_ratio > 1.0
            || self.branch_predication_overhead > 1.0
        {
            return Err("invalid physical parameter");
        }
        if self.phase_count == 0 {
            if fractions
                .iter()
                .chain(&caps)
                .chain(&limits)
                .any(|&x| x != 0.0)
            {
                return Err("passive optics cannot carry clock loads");
            }
        } else if fractions.contains(&0.0)
            || fractions.iter().sum::<f64>() > 1.0
            || (self.waveform == Waveform::TrapezoidalAdiabatic
                && fractions.iter().sum::<f64>() >= 1.0)
            || !caps.iter().all(|x| (1e-100..=1.0).contains(x))
            || !(1e-100..=1e100).contains(&self.drive_resistance_ohm)
            || losses != [0.0; 2]
        {
            return Err("invalid clock intervals, capacitance, resistance or optical loss");
        }
        Ok(())
    }
}
