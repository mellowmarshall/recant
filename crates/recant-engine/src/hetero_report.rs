//! Execute three placements of each kernel. [I] UNCALIBRATED costs apply
//! to exact word-level surrogates, including quantization on the FFT.
//! The energy DP prices one invocation from the actual non-padding slots.
//! Host relay work and base transport are invariant under placement.
//! Only the measured calendar includes overlap, contention and stalls.

use recant_workloads::fft::Cq15;

use crate::counters::Activity;
use crate::gals_exec::{Dir, IslandClock};
use crate::hetero_bridge::{Bridge, IslandSpec, IslandTech, Transceiver};
use crate::hetero_exec::{HeteroExecutor, HeteroRun};
use crate::hetero_kernels::{self as kernels, Stage, Workload};
use crate::hybrid_partition::{
    EoeOverhead, Partition, PartitionObjective, PipelineSpec, StageCost, StagePrices,
};

/// Shared statement of the model boundary for both reports.
pub const PROVENANCE: &str = "[I] UNCALIBRATED ideal word operations, clocks, WDM and converters. No silicon measurements or optical noise model.";

/// [I] UNCALIBRATED conditions shared across all placements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conditions {
    /// Host and digital stage clocks.
    pub electrical: IslandClock,
    /// Clock of each linear stage placed on a mesh.
    pub optical: IslandClock,
    /// Directional conversion assumptions.
    pub transceiver: Transceiver,
    /// FIFO credits per stream.
    pub depth: usize,
    /// Number of wavelengths per optical stream.
    pub wavelength_lanes: usize,
    /// Per-direction edge budget, including stalls.
    pub max_ticks: u64,
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            electrical: IslandTech::Adiabatic2Lal.operating_point().0,
            optical: IslandTech::PhotonicMzi.operating_point().0,
            transceiver: Transceiver::default(),
            depth: 2,
            wavelength_lanes: 2,
            max_ticks: 500_000,
        }
    }
}

impl Conditions {
    fn island(self, stage: &Stage, tech: IslandTech) -> IslandSpec {
        let mut spec = tech.island(&stage.name);
        spec.clock = if tech == IslandTech::PhotonicMzi {
            self.optical
        } else {
            self.electrical
        };
        spec
    }

    /// Model one ideal MZI implementation per eligible stage. The DP's
    /// LiNbO₃ domain identifies this mesh. No second chip is assumed.
    fn prices(self, stage: &Stage) -> StagePrices {
        let cfg = &stage.plan.config;
        let ops = Activity::of_schedule(cfg).busy.iter().sum::<u64>();
        let cost = |tech| {
            let spec = self.island(stage, tech);
            StageCost {
                energy_j: ops as f64 * spec.pj_per_op * 1e-12,
                latency_s: cfg.cycles() as f64 * spec.clock.period_ps as f64 * 1e-12,
                fidelity: 1.0,
            }
        };
        StagePrices {
            digital: cost(IslandTech::Adiabatic2Lal),
            si: None,
            ln: stage.optical.then(|| cost(IslandTech::PhotonicMzi)),
        }
    }

    /// The partitioner charges converters per vector. Every word on
    /// every stream is launched independently by the dynamic machine.
    fn pipeline(self, work: &Workload, words: u64) -> PipelineSpec<StagePrices> {
        let tx = self.transceiver;
        PipelineSpec {
            stages: work.stages.iter().map(|s| self.prices(s)).collect(),
            f_sym_hz: 1e12 / self.optical.period_ps as f64,
            overhead: EoeOverhead {
                e_to_o_energy_j: tx.eo.pj_per_word * words as f64 * 1e-12,
                o_to_e_energy_j: tx.oe.pj_per_word * words as f64 * 1e-12,
                e_to_o_latency_s: tx.eo.latency_ps as f64 * 1e-12,
                o_to_e_latency_s: tx.oe.latency_ps as f64 * 1e-12,
                ..Default::default()
            },
            host_entry: true,
            host_exit: true,
            objective: PartitionObjective::MinEnergy,
            max_latency_s: None,
            min_cumulative_fidelity: None,
        }
    }
}

/// Each architecture uses the same stage plans and two electrical host relays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Architecture {
    /// All stages on 2LAL.
    Monolithic2Lal,
    /// Every eligible stage on MZI. Nonlinear stages stay electrical.
    MonolithicPhotonic,
    /// Exact minimum-energy placement, with both host boundaries.
    OptimalHybrid,
}

/// A verified comparison. Every row matches the uncut engine and inverts
/// all island registers, program counters, latches, port FIFOs and channels.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    /// Kernel identifier.
    pub workload: String,
    /// Placement policy.
    pub architecture: Architecture,
    /// [I] UNCALIBRATED static DP accounting, including both host boundaries.
    pub placement: Partition,
    /// Total over the parallel streams at any stage cut.
    pub words_per_crossing: u64,
    /// Final host records flattened in logical stream order.
    pub output: Vec<u32>,
    /// Measured launches and [I] UNCALIBRATED costs.
    pub forward: HeteroRun,
    /// Independently scheduled inverse and [I] UNCALIBRATED costs.
    pub backward: HeteroRun,
}

/// Deterministic workload and architecture order.
#[derive(Clone, Debug, PartialEq)]
pub struct HeteroReport {
    /// Shared [I] UNCALIBRATED assumptions.
    pub conditions: Conditions,
    /// Only verified rows are returned.
    pub rows: Vec<Comparison>,
}

fn execute(
    work: &Workload,
    conditions: Conditions,
    architecture: Architecture,
    placement: Partition,
    words_per_crossing: u64,
) -> Result<Comparison, String> {
    let input = kernels::host(&work.input, true);
    let output = kernels::host(&work.input, false);
    let stages: Vec<_> = std::iter::once(&input)
        .chain(&work.stages)
        .chain([&output])
        .collect();
    let host = IslandTech::Adiabatic2Lal;
    let techs = std::iter::once(host)
        .chain(placement.assignment.iter().copied().map(IslandTech::from))
        .chain([host]);
    let plans = stages
        .iter()
        .zip(techs)
        .map(|(s, tech)| (conditions.island(s, tech), s.plan.clone()))
        .collect();
    let mut links = Vec::new();
    for (i, pair) in stages.windows(2).enumerate() {
        for (&from, &to) in pair[0].ports.iter().zip(&pair[1].ports) {
            links.push(Bridge {
                from: (i, from),
                to: (i + 1, to),
                depth: conditions.depth,
                wavelength_lanes: conditions.wavelength_lanes,
                flight_ps: 120,
                pj_per_word: 0.125,
            });
        }
    }
    let mut machine =
        HeteroExecutor::new(plans, &links, conditions.transceiver).map_err(|e| format!("{e:?}"))?;
    let initial = machine.state();
    let traverse = |m: &mut HeteroExecutor, dir| {
        m.run(dir, conditions.max_ticks)
            .map_err(|e| format!("{e:?}"))?;
        let run = m.stats();
        let expected = placement.eoe_crossings as u128 * u128::from(words_per_crossing);
        if run.eoe_events() != expected
            || run.eo_events != run.oe_events
            || run
                .bridges
                .iter()
                .zip(work.input.iter().cycle())
                .any(|(b, stream)| b.traffic.words != stream.len() as u64)
        {
            return Err(format!(
                "{} {dir:?} conversion or traffic mismatch",
                work.name
            ));
        }
        Ok(run)
    };
    let forward = traverse(&mut machine, Dir::Forward)?;
    let end = machine.state();
    let sink = end.islands.len() - 1;
    if end.channels.iter().any(|q| !q.is_empty())
        || end.islands.iter().enumerate().any(|(i, state)| {
            state.inputs.iter().any(|p| !p.is_empty())
                || state.latches != initial.islands[i].latches
                || state.outputs.iter().enumerate().any(|(p, actual)| {
                    if i == sink && p < work.reference.len() {
                        actual != &work.reference[p]
                    } else {
                        !actual.is_empty()
                    }
                })
        })
    {
        return Err(format!("{} forward mismatch", work.name));
    }
    let output = end.islands[sink]
        .outputs
        .iter()
        .flatten()
        .copied()
        .collect();
    let backward = traverse(&mut machine, Dir::Backward)?;
    if machine.state() != initial {
        return Err(format!("{} inversion failed", work.name));
    }
    Ok(Comparison {
        workload: work.name.into(),
        architecture,
        placement,
        words_per_crossing,
        output,
        forward,
        backward,
    })
}

fn compare(work: Workload, conditions: Conditions) -> Result<Vec<Comparison>, String> {
    let words = work.input.iter().map(|s| s.len() as u64).sum();
    let placements = conditions
        .pipeline(&work, words)
        .placements()
        .map_err(|e| e.to_string())?;
    use Architecture::*;
    [Monolithic2Lal, MonolithicPhotonic, OptimalHybrid]
        .into_iter()
        .zip(placements)
        .map(|(arch, placement)| execute(&work, conditions, arch, placement, words))
        .collect()
}

/// Compare a caller's eight complex Q15 samples, including saturation cases.
pub fn compare_fft8(input: [Cq15; 8], conditions: Conditions) -> Result<HeteroReport, String> {
    Ok(HeteroReport {
        conditions,
        rows: compare(kernels::fft8(input)?, conditions)?,
    })
}

/// Run the four benchmark records, requiring complete parity, EOE
/// conservation and clean reversal before publishing any comparison.
pub fn compare_workloads(conditions: Conditions) -> Result<HeteroReport, String> {
    let input = std::array::from_fn(|i| Cq15 {
        re: (i as i16 - 3) * 1000,
        im: if i % 2 == 0 { 500 } else { -500 } * i as i16,
    });
    let mut report = compare_fft8(input, conditions)?;
    for work in [kernels::fir()?, kernels::feistel()?, kernels::mixed()?] {
        report.rows.extend(compare(work, conditions)?);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_wrong_cut_count_and_single_bit_reference_error() {
        let mut work = kernels::mixed().unwrap();
        let c = Conditions::default();
        let [_, _, path] = c.pipeline(&work, 4).placements().unwrap();
        let mut wrong = path.clone();
        wrong.eoe_crossings += 1;
        let check = |work: &Workload, placement| {
            execute(work, c, Architecture::OptimalHybrid, placement, 4).unwrap_err()
        };
        assert!(check(&work, wrong).contains("conversion or traffic mismatch"));
        work.reference[0][0] ^= 1;
        assert!(check(&work, path).contains("forward mismatch"));
    }
}
