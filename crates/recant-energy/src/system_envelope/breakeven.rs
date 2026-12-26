use super::model::Curve;
use super::{SystemArchKind, SystemEnvelope, SystemPoint, frequency};

/// Inclusive range in which the system matches or beats the fixed CMOS energy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrequencyWindow {
    /// Lowest feasible clock within the sweep.
    pub f_min_hz: f64,
    /// Highest feasible clock within the sweep.
    pub f_max_hz: f64,
}

/// Continuous optima and all connected feasible intervals.
#[derive(Clone, Debug, PartialEq)]
pub struct FrequencyEnvelope {
    /// Minimum-energy point, preferring the lower clock on ties.
    pub min_energy: SystemPoint,
    /// Minimum energy-delay product.
    pub min_edp: SystemPoint,
    /// Zero, one or two closed intervals. CMOS has only its fixed clock.
    pub windows: Vec<FrequencyWindow>,
}

/// Feasible nonnegative traffic at fixed clock and efficiency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrafficLimit {
    /// Even the no-traffic configuration costs more than CMOS.
    Never,
    /// Zero marginal cost with a feasible base system.
    Unbounded,
    /// Maximum bits per operation at energy parity.
    At(f64),
}

/// Energy parity surfaces at the supplied clock. For duty and WPE, a
/// strict win requires exceeding the threshold. None means no strict win.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thresholds {
    /// Evaluation clock in hertz.
    pub freq_hz: f64,
    /// Electrical SerDes budget against CMOS.
    pub serdes_max_link_bits_per_op: TrafficLimit,
    /// WDM budget against CMOS, including conversion and laser.
    pub wdm_max_link_bits_per_op: TrafficLimit,
    /// Minimum WPE relative to the monolithic island.
    pub min_wpe_vs_monolithic: Option<f64>,
    /// Minimum WPE relative to the fixed comparator.
    pub min_wpe_vs_cmos: Option<f64>,
    /// Minimum WPE for both comparisons simultaneously.
    pub min_wpe: Option<f64>,
    /// Minimum parked fraction relative to continuously clocked idle contexts.
    pub min_park_duty: Option<f64>,
}

fn traffic(headroom: f64, price: f64) -> Result<TrafficLimit, String> {
    if !price.is_finite() {
        return Err("link cost overflow".into());
    }
    if headroom < 0.0 {
        Ok(TrafficLimit::Never)
    } else if price == 0.0 {
        Ok(TrafficLimit::Unbounded)
    } else {
        let bits = headroom / price;
        if !bits.is_finite() {
            return Err("link threshold overflow".into());
        }
        Ok(TrafficLimit::At(bits))
    }
}

fn threshold(charge: f64, savings: f64) -> Result<Option<f64>, String> {
    if !charge.is_finite() || !savings.is_finite() {
        return Err("non-finite breakeven terms".into());
    }
    Ok((savings > charge).then(|| charge / savings))
}

impl SystemEnvelope {
    /// Solve the affine traffic and parking budgets and the reciprocal WPE
    /// budget. Each idle context incurs a single switching charge per batch.
    pub fn thresholds(&self, freq_hz: f64) -> Result<Thresholds, String> {
        use SystemArchKind::*;
        let c = self.cfg;
        let mut unloaded = *self;
        unloaded.cfg.link_bits_per_op = 0.0;
        let headroom = |arch| -> Result<f64, String> {
            Ok(c.e_cmos_j_per_op - unloaded.evaluate(arch, freq_hz)?.energy_per_op_j)
        };
        let serdes_max_link_bits_per_op = traffic(
            headroom(MultiIslandRtwoSerDes)?,
            c.serdes_pj_per_bit * 1e-12,
        )?;
        let wdm_max_link_bits_per_op = traffic(
            headroom(Hybrid2LalPhotonicWdm)?,
            (c.eoe_pj_per_bit + c.wdm_launch_pj_per_bit / c.eta_wpe) * 1e-12,
        )?;
        let mono = self
            .evaluate(Monolithic2Lal4Phase, freq_hz)?
            .energy_per_op_j;
        let launch = c.alpha * c.mzi_launch_j_per_op
            + c.link_bits_per_op * (c.wdm_launch_pj_per_bit * 1e-12);
        let conversion = c.link_bits_per_op * (c.eoe_pj_per_bit * 1e-12);
        let min_wpe_vs_monolithic = threshold(launch, c.alpha * mono - conversion)?;
        let min_wpe_vs_cmos = threshold(
            launch,
            c.e_cmos_j_per_op - (1.0 - c.alpha) * mono - conversion,
        )?;
        let min_wpe = min_wpe_vs_cmos
            .zip(min_wpe_vs_monolithic)
            .map(|(a, b)| a.max(b));
        let stopped = c.parked_w_per_bit * self.terms.leak_scale / freq_hz;
        let min_park_duty = threshold(
            c.wake_park_j_per_bit,
            c.batch_cycles as f64 * (c.hold_j_per_bit_cycle - stopped),
        )?;
        Ok(Thresholds {
            freq_hz,
            serdes_max_link_bits_per_op,
            wdm_max_link_bits_per_op,
            min_wpe_vs_monolithic,
            min_wpe_vs_cmos,
            min_wpe,
            min_park_duty,
        })
    }

    /// Solve E(f) = E_cmos on one monotone piece. Multiplication by
    /// f (1+k f) gives a quadratic before saturation. Compute the larger
    /// magnitude root without subtractive cancellation and use the product
    /// of roots for the other. Saturation leaves just D + L/f = budget.
    fn crossing(&self, c: Curve, lo: f64, hi: f64) -> Option<f64> {
        let t = self.terms;
        let budget = self.cfg.e_cmos_j_per_op
            - (c.retention_j + c.wake_j + c.rtwo_j + c.link_j + c.optical_j);
        let leak = c.leak_w + c.parked_w;
        let inside = |f: &f64| (lo..=hi).contains(f);
        if lo >= t.clamp_hz {
            return Some(leak / (budget - c.swing_j)).filter(inside);
        }
        let a = c.swing_j * (t.k + t.loss_slope) - t.k * budget;
        let b = c.swing_j * t.loss_zero - budget + t.k * leak;
        if a == 0.0 {
            return Some(-leak / b).filter(inside);
        }
        let discriminant = b.mul_add(b, -4.0 * a * leak);
        let q = -0.5 * (b + discriminant.sqrt().copysign(b));
        [q / a, leak / q].into_iter().find(inside)
    }

    /// Below the clamp E = C + D (a + (b+k) f)/(1+k f) + L/f.
    /// The derivative vanishes when sqrt(D (b+k (1-a))) f = sqrt(L) (1+k f).
    /// Above the clamp E = C + D + L/f. E/f is nonincreasing on both pieces.
    /// Splitting at both turning points also captures a disconnected second win.
    pub fn solve(
        &self,
        arch: SystemArchKind,
        f_min_hz: f64,
        f_max_hz: f64,
    ) -> Result<FrequencyEnvelope, String> {
        frequency(f_min_hz)?;
        frequency(f_max_hz)?;
        if f_min_hz >= f_max_hz {
            return Err("frequency interval must be increasing".into());
        }
        let point = |f| self.evaluate(arch, f);
        let mut min_energy = point(f_min_hz)?;
        let min_edp = point(f_max_hz)?;
        if arch == SystemArchKind::ReferenceRv32Cmos {
            let f = self.cfg.f_cmos_hz;
            return Ok(FrequencyEnvelope {
                min_energy,
                min_edp,
                windows: vec![FrequencyWindow {
                    f_min_hz: f,
                    f_max_hz: f,
                }],
            });
        }
        let t = self.terms;
        let c = self.curve(arch);
        let split = t.clamp_hz.clamp(f_min_hz, f_max_hz);
        let mut knots = vec![f_min_hz];
        if split > f_min_hz {
            let root_leak = (c.leak_w + c.parked_w).sqrt();
            let slope = c.swing_j * (t.loss_slope + t.k * (1.0 - t.loss_zero));
            let denom = slope.sqrt() - t.k * root_leak;
            if denom > 0.0 {
                let stationary = root_leak / denom;
                if stationary > f_min_hz && stationary < split {
                    knots.push(stationary);
                }
            }
            knots.push(split);
        }
        if split < f_max_hz {
            knots.push(f_max_hz);
        }
        let beats = |f| Ok(point(f)?.energy_per_op_j <= self.cfg.e_cmos_j_per_op);
        let mut windows: Vec<FrequencyWindow> = Vec::new();
        for pair in knots.windows(2) {
            let (lo, hi) = (pair[0], pair[1]);
            let right = point(hi)?;
            if right.energy_per_op_j < min_energy.energy_per_op_j {
                min_energy = right;
            }
            let crossing = || self.crossing(c, lo, hi);
            let (start, end) = match (beats(lo)?, beats(hi)?) {
                (false, false) => continue,
                (true, true) => (lo, hi),
                (true, false) => (lo, boundary(lo, hi, crossing(), beats)?),
                (false, true) => (boundary(hi, lo, crossing(), beats)?, hi),
            };
            if let Some(last) = windows.last_mut()
                && last.f_max_hz == start
            {
                last.f_max_hz = end;
            } else {
                windows.push(FrequencyWindow {
                    f_min_hz: start,
                    f_max_hz: end,
                });
            }
        }
        Ok(FrequencyEnvelope {
            min_energy,
            min_edp,
            windows,
        })
    }
}

/// On a monotone segment, refine to adjacent representable positive clocks.
/// Verify the analytical root against the ledger, retaining a full bracket
/// if rounding near a tangent put the root outside the segment. Positive
/// float bit patterns are ordered, so refinement takes at most 63 steps.
fn boundary(
    inside: f64,
    outside: f64,
    root: Option<f64>,
    beats: impl Fn(f64) -> Result<bool, String>,
) -> Result<f64, String> {
    let (mut yes, mut no) = (inside.to_bits(), outside.to_bits());
    if let Some(f) = root {
        let bits = f.to_bits();
        for probe in [bits, bits - 1, bits + 1] {
            if probe > yes.min(no) && probe < yes.max(no) {
                if beats(f64::from_bits(probe))? {
                    yes = probe;
                } else {
                    no = probe;
                }
            }
        }
    }
    while yes.abs_diff(no) > 1 {
        let mid = yes.midpoint(no);
        if beats(f64::from_bits(mid))? {
            yes = mid;
        } else {
            no = mid;
        }
    }
    Ok(f64::from_bits(yes))
}
