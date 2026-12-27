use super::buffers::size;
use super::extract::{PERIOD_PS, Work, domain};
use super::{Objective, OptimizedSpatialProgram, SpatialMirOptError, SpatialOptConfig};
use crate::spatial_opt::{Cut, Partition, SpatialDomain, partition::optimize_physical};
use recant_mir::spatial::{LinkKind, SpatialProgram, cost, wf};
use recant_mir::target::TargetArch;
use std::collections::BTreeMap;

type Error = SpatialMirOptError;

fn score(plan: &Partition, objective: Objective) -> f64 {
    match objective {
        Objective::MinEnergy => plan.energy_pj,
        Objective::MinEdp => plan.energy_pj * plan.latency_ps,
    }
}

/// Sample MIR's own link profiles at both endpoint extremes. WDM charges
/// one identical conversion per electrical endpoint. The delay includes
/// serialization and all launches, even between like regions.
struct Prices {
    media: Vec<[f64; 4]>,
    delay: Vec<[f64; 4]>,
    converter: Vec<f64>,
}

impl Prices {
    fn measure(p: &SpatialProgram) -> Result<Self, Error> {
        let mut probe = p.clone();
        let indices: BTreeMap<_, _> = p
            .topology
            .channels
            .iter()
            .enumerate()
            .map(|(i, ch)| (ch.id, i))
            .collect();
        let n = indices.len();
        let mut media = vec![[0.0; 4]; n];
        let mut delay = vec![[0.0; 4]; n];
        let mut converter = vec![0.0; n];
        for r in &mut probe.topology.regions {
            r.arch = TargetArch::OpticalMzi;
        }
        for link in LinkKind::ALL {
            for ch in &mut probe.topology.channels {
                ch.link = link;
            }
            for row in cost::report(&probe)?.links {
                let i = indices[&row.id];
                media[i][link as usize] = row.total_pj;
                delay[i][link as usize] = row.total_latency_ps as f64;
            }
        }
        for r in &mut probe.topology.regions {
            r.arch = TargetArch::Adiabatic2Lal;
        }
        for ch in &mut probe.topology.channels {
            ch.link = LinkKind::OpticalWdm;
        }
        for row in cost::report(&probe)?.links {
            let i = indices[&row.id];
            let total_fj = (row.total_pj * 1000.0).round();
            let light_fj = (media[i][LinkKind::OpticalWdm as usize] * 1000.0).round();
            converter[i] = (total_fj - light_fj) / 2000.0;
        }
        Ok(Self {
            media,
            delay,
            converter,
        })
    }

    fn solve(
        &self,
        p: &SpatialProgram,
        work: &Work,
        objective: Objective,
        fixed: bool,
    ) -> Result<(Partition, Vec<usize>), Error> {
        let stages = work.stages(p, fixed);
        let price = |i: usize, from, to, link: LinkKind| {
            let optical = usize::from(from == SpatialDomain::Optical)
                + usize::from(to == SpatialDomain::Optical);
            if fixed {
                if link != p.topology.channels[i].link {
                    return None;
                }
            } else if (link == LinkKind::OpticalWdm) != (optical > 0)
                || (link == LinkKind::SyncWire && from != to)
            {
                return None;
            }
            let conversions = if link == LinkKind::OpticalWdm {
                2 - optical
            } else {
                0
            };
            let cut = Cut {
                edge: i,
                link,
                link_pj: self.media[i][link as usize],
                eoe_pj: self.converter[i] * conversions as f64,
                eoe: conversions != 0,
            };
            Some((cut, self.delay[i][link as usize]))
        };
        optimize_physical(&stages, &work.edges, &price, objective).map_err(|reason| match reason {
            "cyclic placement graph" => Error::Cycle,
            _ => Error::Placement(reason),
        })
    }
}

/// MIR accepts electrical links on optical ports and wires across clocks.
/// Price such inputs at the required WDM or asynchronous bond before
/// comparing placements. Even on a tie the output must have legal ports.
fn legalize(p: &mut SpatialProgram, work: &Work) {
    for (r, profile) in p.topology.regions.iter_mut().zip(&work.regions) {
        if r.arch == TargetArch::OpticalMzi && profile.requires_electrical() {
            r.arch = TargetArch::Adiabatic2Lal;
            r.clock_period_ps = PERIOD_PS[SpatialDomain::Lal2 as usize];
        }
    }
    let specs: BTreeMap<_, _> = p.topology.regions.iter().map(|r| (r.id, r)).collect();
    for ch in &mut p.topology.channels {
        let (src, dst) = (specs[&ch.src], specs[&ch.dst]);
        if [domain(src), domain(dst)].contains(&SpatialDomain::Optical) {
            ch.link = LinkKind::OpticalWdm;
        } else if ch.link == LinkKind::SyncWire && src.clock_period_ps != dst.clock_period_ps {
            ch.link = LinkKind::HybridBond;
        }
    }
}

fn install(p: &mut SpatialProgram, plan: &Partition) {
    for (r, &d) in p.topology.regions.iter_mut().zip(&plan.domains) {
        r.arch = if d == SpatialDomain::Optical {
            TargetArch::OpticalMzi
        } else {
            TargetArch::Adiabatic2Lal
        };
        r.clock_period_ps = PERIOD_PS[d as usize];
    }
    for cut in &plan.cuts {
        p.topology.channels[cut.edge].link = cut.link;
    }
}

/// Validate first, search the four physical domains and all four media,
/// and resize the original traces. Legal input placements win score ties.
/// Empty FIFOs are always checked. Supply an initial state to require
/// liveness for its marking too. Use [super::verify_rewrite_equivalence]
/// to obtain a bit-exact execution witness for a particular input.
pub fn optimize_spatial_program(
    program: &SpatialProgram,
    config: SpatialOptConfig,
) -> Result<OptimizedSpatialProgram, Error> {
    wf::check(program)?;
    if config.min_capacity == 0 {
        return Err(Error::ZeroCapacity);
    }
    let work = Work::extract(program)?;
    let mut optimized = program.clone();
    legalize(&mut optimized, &work);
    let prices = Prices::measure(program)?;
    let (baseline, order) = prices.solve(&optimized, &work, config.objective, true)?;
    let (candidate, _) = prices.solve(&optimized, &work, config.objective, false)?;
    let baseline_cost = score(&baseline, config.objective);
    let placement = if score(&candidate, config.objective) < baseline_cost {
        install(&mut optimized, &candidate);
        candidate
    } else {
        baseline
    };
    let buffers = size(&mut optimized, &order, &config)?;
    wf::check(&optimized)?;
    Ok(OptimizedSpatialProgram {
        optimized,
        baseline_cost,
        optimized_cost: score(&placement, config.objective),
        placement,
        buffers,
        regions: work.regions,
        channels: work.channels,
    })
}

/// Price the declared clocks and links without searching or resizing them.
pub(crate) fn fixed_placement(p: &SpatialProgram) -> Result<Partition, Error> {
    wf::check(p)?;
    let work = Work::extract(p)?;
    Prices::measure(p)?
        .solve(p, &work, Objective::MinEnergy, true)
        .map(|(placement, _)| placement)
}
