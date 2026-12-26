//! Exact prefix DP. Equal final domains admit identical continuations.
//! Every continuation adds nonnegative energy and latency and multiplies
//! fidelity by a factor in [0, 1], preserving dominance in all three axes.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::Domain::*;
use super::{
    Domain, HybridPartitionReport, Partition, PartitionError, PartitionObjective, PipelineSpec,
    StageCost, StagePrices,
};

const MAX_FRONTIER: usize = 16_384;

impl Partition {
    fn empty() -> Self {
        Self {
            assignment: Vec::new(),
            eoe_crossings: 0,
            chip_crossings: 0,
            total_energy_j: 0.0,
            total_latency_s: 0.0,
            edp_js: 0.0,
            cumulative_fidelity: 1.0,
            energy_savings_vs_2lal: 0.0,
            meets_constraints: true,
        }
    }

    fn cross<T>(&mut self, spec: &PipelineSpec<T>, destination: Domain) {
        let from = self
            .assignment
            .last()
            .copied()
            .or(spec.host_entry.then_some(Adiabatic2Lal));
        let b = spec.overhead;
        let (energy, latency) = match from {
            None => return,
            Some(origin) if origin == destination => return,
            Some(Adiabatic2Lal) => {
                self.eoe_crossings += 1;
                (b.e_to_o_energy_j, b.e_to_o_latency_s)
            }
            Some(_) if destination == Adiabatic2Lal => {
                self.eoe_crossings += 1;
                (b.o_to_e_energy_j, b.o_to_e_latency_s)
            }
            Some(_) => {
                self.chip_crossings += 1;
                (b.chip_crossing_energy_j, b.chip_crossing_latency_s)
            }
        };
        self.total_energy_j += energy;
        self.total_latency_s += latency;
    }

    fn append<T>(
        &mut self,
        spec: &PipelineSpec<T>,
        domain: Domain,
        cost: StageCost,
    ) -> Result<(), PartitionError> {
        self.cross(spec, domain);
        self.assignment.push(domain);
        self.total_energy_j += cost.energy_j;
        self.total_latency_s += cost.latency_s;
        self.cumulative_fidelity *= cost.fidelity;
        if spec.host_exit && self.assignment.len() == spec.stages.len() {
            self.cross(spec, Adiabatic2Lal);
        }
        self.edp_js = self.total_energy_j * self.total_latency_s;
        if !self.edp_js.is_finite()
            || self.edp_js <= 0.0
            || !(0.0..=1.0).contains(&self.cumulative_fidelity)
        {
            return Err(PartitionError::NumericOverflow);
        }
        self.meets_constraints = spec
            .max_latency_s
            .is_none_or(|cap| self.total_latency_s <= cap)
            && spec
                .min_cumulative_fidelity
                .is_none_or(|floor| self.cumulative_fidelity >= floor);
        Ok(())
    }

    fn relative_to(mut self, base_j: f64) -> Result<Self, PartitionError> {
        self.energy_savings_vs_2lal = 1.0 - self.total_energy_j / base_j;
        if !self.energy_savings_vs_2lal.is_finite() {
            return Err(PartitionError::NumericOverflow);
        }
        Ok(self)
    }

    fn score(&self, objective: PartitionObjective) -> f64 {
        match objective {
            PartitionObjective::MinEnergy => self.total_energy_j,
            PartitionObjective::MinLatency => self.total_latency_s,
            PartitionObjective::MinEdp => self.edp_js,
        }
    }

    fn compare(&self, other: &Self, objective: PartitionObjective) -> Ordering {
        self.score(objective)
            .total_cmp(&other.score(objective))
            .then_with(|| self.total_energy_j.total_cmp(&other.total_energy_j))
            .then_with(|| self.total_latency_s.total_cmp(&other.total_latency_s))
            .then_with(|| {
                other
                    .cumulative_fidelity
                    .total_cmp(&self.cumulative_fidelity)
            })
            .then_with(|| self.assignment.cmp(&other.assignment))
    }
}

/// Collapse inactive axes, then sweep in ascending primary cost and
/// descending fidelity. The map stores the best fidelity attainable at or
/// below each secondary breakpoint. Positive finite seconds sort by their
/// IEEE bits. No epsilon or bucketing is used, even when two paths differ
/// by one representable value.
fn prune<T>(spec: &PipelineSpec<T>, paths: &mut Vec<Partition>) -> Result<(), PartitionError> {
    let single_axis = (spec.objective == PartitionObjective::MinLatency
        && spec.min_cumulative_fidelity.is_none())
        || (spec.objective == PartitionObjective::MinEnergy
            && spec.max_latency_s.is_none()
            && spec.min_cumulative_fidelity.is_none());
    if single_axis {
        if let Some(best) = paths
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.compare(b, spec.objective))
            .map(|(i, _)| i)
        {
            paths.swap(0, best);
            paths.truncate(1);
        }
        return Ok(());
    }
    let primary = if spec.objective == PartitionObjective::MinLatency {
        PartitionObjective::MinLatency
    } else {
        PartitionObjective::MinEnergy
    };
    let track_latency = spec.objective == PartitionObjective::MinEdp
        || (spec.objective == PartitionObjective::MinEnergy && spec.max_latency_s.is_some());
    paths.sort_unstable_by(|a, b| a.compare(b, primary));
    let mut envelope = BTreeMap::<u64, f64>::new();
    paths.retain(|path| {
        let key = if track_latency {
            path.total_latency_s.to_bits()
        } else {
            0
        };
        let fidelity = if spec.min_cumulative_fidelity.is_some() {
            path.cumulative_fidelity
        } else {
            1.0
        };
        if envelope
            .range(..=key)
            .next_back()
            .is_some_and(|(_, &f)| f >= fidelity)
        {
            return false;
        }
        while let Some((&k, &f)) = envelope.range(key..).next() {
            if f > fidelity {
                break;
            }
            envelope.remove(&k);
        }
        envelope.insert(key, fidelity);
        true
    });
    if paths.len() > MAX_FRONTIER {
        return Err(PartitionError::FrontierTooLarge);
    }
    Ok(())
}

fn optimal<T>(spec: &PipelineSpec<T>, prices: &[StagePrices]) -> Result<Partition, PartitionError> {
    let mut prefixes = vec![Partition::empty()];
    for row in prices {
        let mut next = Vec::new();
        for domain in Domain::ALL {
            let Some(cost) = row.cost(domain) else {
                continue;
            };
            let mut ending_here = Vec::new();
            for prefix in &prefixes {
                let mut path = prefix.clone();
                path.append(spec, domain, cost)?;
                if path.meets_constraints {
                    ending_here.push(path);
                }
            }
            prune(spec, &mut ending_here)?;
            next.extend(ending_here);
        }
        if next.is_empty() {
            return Err(PartitionError::Infeasible);
        }
        prefixes = next;
    }
    prefixes
        .into_iter()
        .min_by(|a, b| a.compare(b, spec.objective))
        .ok_or(PartitionError::Infeasible)
}

fn fixed<T>(
    spec: &PipelineSpec<T>,
    prices: &[StagePrices],
    choose: impl Fn(&StagePrices) -> Domain,
) -> Result<Option<Partition>, PartitionError> {
    let mut path = Partition::empty();
    for row in prices {
        let domain = choose(row);
        let Some(cost) = row.cost(domain) else {
            return Ok(None);
        };
        path.append(spec, domain, cost)?;
    }
    Ok(Some(path))
}

impl PipelineSpec<StagePrices> {
    /// Evaluate both forced baselines and the exact optimum using the
    /// same transition, host boundary and feasibility rules as the catalogue.
    pub(crate) fn placements(&self) -> Result<[Partition; 3], PartitionError> {
        self.validate()?;
        let baseline = |optical: bool| {
            fixed(self, &self.stages, |row| {
                if optical && row.ln.is_some() {
                    PhotonicLn
                } else if optical && row.si.is_some() {
                    PhotonicSi
                } else {
                    Adiabatic2Lal
                }
            })?
            .ok_or(PartitionError::Infeasible)
        };
        let digital = baseline(false)?;
        let base = digital.total_energy_j;
        Ok([
            digital,
            baseline(true)?.relative_to(base)?,
            optimal(self, &self.stages)?.relative_to(base)?,
        ])
    }
}

pub(super) fn solve(
    spec: &PipelineSpec,
    prices: Vec<StagePrices>,
    stage2_label: String,
) -> Result<HybridPartitionReport, PartitionError> {
    let uniform = |domain| fixed(spec, &prices, |_| domain);
    let all_2lal = uniform(Adiabatic2Lal)?.ok_or(PartitionError::Infeasible)?;
    let base = all_2lal.total_energy_j;
    let optical = |domain| uniform(domain)?.map(|p| p.relative_to(base)).transpose();
    Ok(HybridPartitionReport {
        spec: spec.clone(),
        stage2_label,
        all_2lal,
        all_photonic_si: optical(PhotonicSi)?,
        all_photonic_ln: optical(PhotonicLn)?,
        optimal_hybrid: optimal(spec, &prices)?.relative_to(base)?,
        prices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hybrid_partition::{EoeOverhead, StageKind, StageSpec};

    fn cost(energy_j: f64, latency_s: f64, fidelity: f64) -> StageCost {
        StageCost {
            energy_j,
            latency_s,
            fidelity,
        }
    }

    fn spec() -> PipelineSpec {
        PipelineSpec {
            stages: vec![
                StageSpec {
                    name: String::new(),
                    kind: StageKind::ButterflyFft
                };
                3
            ],
            f_sym_hz: 25e9,
            overhead: EoeOverhead::default(),
            host_entry: false,
            host_exit: false,
            objective: PartitionObjective::MinEdp,
            max_latency_s: None,
            min_cumulative_fidelity: None,
        }
    }

    #[test]
    fn a_higher_prefix_edp_can_win_after_a_slow_suffix() {
        let rows = [
            StagePrices {
                digital: cost(4.0, 1.0, 1.0),
                si: Some(cost(1.0, 8.0, 0.99)),
                ln: None,
            },
            StagePrices {
                digital: cost(1.0, 1.0, 1.0),
                si: None,
                ln: None,
            },
            StagePrices {
                digital: cost(1.0, 100.0, 1.0),
                si: None,
                ln: None,
            },
        ];
        let best = optimal(&spec(), &rows).unwrap();
        assert_eq!(best.assignment, [PhotonicSi, Adiabatic2Lal, Adiabatic2Lal]);
        assert_eq!(best.edp_js, 3.0 * 109.0);
    }

    #[test]
    fn expensive_prefix_fidelity_can_be_essential_to_feasibility() {
        let mut s = spec();
        s.min_cumulative_fidelity = Some(0.90);
        s.max_latency_s = Some(6.0);
        let rows = [
            StagePrices {
                digital: cost(3.0, 3.0, 1.0),
                si: Some(cost(1.0, 1.0, 0.91)),
                ln: None,
            },
            StagePrices {
                digital: cost(1.0, 1.0, 1.0),
                si: None,
                ln: None,
            },
            StagePrices {
                digital: cost(4.0, 9.0, 1.0),
                si: None,
                ln: Some(cost(1.0, 2.0, 0.90)),
            },
        ];
        assert_eq!(
            optimal(&s, &rows).unwrap().assignment,
            [Adiabatic2Lal, Adiabatic2Lal, PhotonicLn]
        );
        s.min_cumulative_fidelity = Some(0.90_f64.next_up());
        assert_eq!(optimal(&s, &rows), Err(PartitionError::Infeasible));
    }

    #[test]
    fn direct_chip_handoffs_are_priced_both_ways() {
        let mut s = spec();
        s.objective = PartitionObjective::MinEnergy;
        s.overhead.chip_crossing_energy_j = 1.0;
        s.overhead.chip_crossing_latency_s = 2.0;
        let row = |si, ln| StagePrices {
            digital: cost(100.0, 1.0, 1.0),
            si: Some(cost(si, 1.0, 0.98)),
            ln: Some(cost(ln, 1.0, 0.99)),
        };
        let rows = [row(1.0, 8.0), row(8.0, 1.0), row(1.0, 8.0)];
        let best = optimal(&s, &rows).unwrap();
        assert_eq!(best.assignment, [PhotonicSi, PhotonicLn, PhotonicSi]);
        assert_eq!((best.eoe_crossings, best.chip_crossings), (0, 2));
        assert_eq!((best.total_energy_j, best.total_latency_s), (5.0, 7.0));
        assert_eq!(best.cumulative_fidelity, 0.98 * 0.99 * 0.98);
        s.overhead.chip_crossing_energy_j = 5.0;
        assert_eq!(optimal(&s, &rows).unwrap().assignment, [PhotonicSi; 3]);
    }

    fn path(energy_j: f64, latency_s: f64, fidelity: f64) -> Partition {
        Partition {
            assignment: vec![Adiabatic2Lal],
            eoe_crossings: 0,
            chip_crossings: 0,
            total_energy_j: energy_j,
            total_latency_s: latency_s,
            edp_js: energy_j * latency_s,
            cumulative_fidelity: fidelity,
            energy_savings_vs_2lal: 0.0,
            meets_constraints: true,
        }
    }

    #[test]
    fn prune_collapses_unused_axes_for_constrained_single_axis_objectives() {
        let mut s = spec();
        s.objective = PartitionObjective::MinLatency;
        s.max_latency_s = Some(10.0);
        let mut lat_only = vec![path(1.0, 5.0, 0.99), path(9.0, 2.0, 0.95)];
        prune(&s, &mut lat_only).unwrap();
        assert_eq!(lat_only.len(), 1);
        assert_eq!(lat_only[0].total_latency_s, 2.0);

        s.objective = PartitionObjective::MinEnergy;
        s.max_latency_s = None;
        s.min_cumulative_fidelity = Some(0.90);
        let mut ef = vec![
            path(1.0, 9.0, 0.95),
            path(2.0, 1.0, 0.94),
            path(3.0, 5.0, 0.98),
        ];
        prune(&s, &mut ef).unwrap();
        assert_eq!(ef.len(), 2);
        assert_eq!(ef[0].total_energy_j, 1.0);
        assert_eq!(ef[1].total_energy_j, 3.0);

        s.objective = PartitionObjective::MinLatency;
        let mut tf = vec![
            path(9.0, 1.0, 0.95),
            path(1.0, 2.0, 0.94),
            path(5.0, 3.0, 0.98),
        ];
        prune(&s, &mut tf).unwrap();
        assert_eq!(tf.len(), 2);
        assert_eq!(tf[0].total_latency_s, 1.0);
        assert_eq!(tf[1].total_latency_s, 3.0);
    }

    #[test]
    fn prune_rejects_frontier_exceeding_max_frontier() {
        let s = spec();
        let make = |n: usize| {
            (0..n)
                .map(|i| path((i + 1) as f64, (n + 1 - i) as f64, 1.0))
                .collect::<Vec<_>>()
        };
        let mut at_limit = make(MAX_FRONTIER);
        prune(&s, &mut at_limit).unwrap();
        assert_eq!(at_limit.len(), MAX_FRONTIER);
        let mut over = make(MAX_FRONTIER + 1);
        assert_eq!(prune(&s, &mut over), Err(PartitionError::FrontierTooLarge));
    }
}
