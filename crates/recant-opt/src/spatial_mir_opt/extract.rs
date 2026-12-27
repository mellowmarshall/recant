use super::{ChannelProfile, RegionProfile, SpatialMirOptError};
use crate::spatial_opt::{DataflowEdge, SpatialDomain, StageNode};
use recant_mir::spatial::{ChannelOp, LinkKind, RegionSpec, SpatialProgram};
use recant_mir::target::TargetArch;
use std::collections::BTreeMap;

type Error = SpatialMirOptError;

/// [I] UNCALIBRATED periods in 2LAL, S2LAL, RTWO and MZI order.
/// MIR shares the adiabatic target across the three electrical clocks.
pub(super) const PERIOD_PS: [u64; 4] = [300, 200, 100, 50];

pub(super) fn domain(r: &RegionSpec) -> SpatialDomain {
    use SpatialDomain::*;
    match r.arch {
        TargetArch::OpticalMzi => Optical,
        TargetArch::PisaT => S2Lal,
        TargetArch::NativeHost => Rtwo,
        TargetArch::Adiabatic2Lal if r.clock_period_ps == PERIOD_PS[S2Lal as usize] => S2Lal,
        TargetArch::Adiabatic2Lal if r.clock_period_ps == PERIOD_PS[Rtwo as usize] => Rtwo,
        TargetArch::Adiabatic2Lal => Lal2,
    }
}

impl RegionProfile {
    pub(super) fn requires_electrical(&self) -> bool {
        self.adds > 0 || self.commits > 0
    }

    /// [I] UNCALIBRATED pJ per operation. Use the spatial suite's
    /// linear, ARX and control families. Link energy covers launches.
    /// Each local or channel operation occupies one issue opportunity.
    pub(super) fn stage(&self, r: &RegionSpec, fixed: bool) -> StageNode {
        let slots = self.adds + self.rotations + self.xors + self.swaps + self.transfers;
        let mut energy = [0.0; 4];
        for (count, prices) in [
            (self.adds, [5.0, 3.0, 4.0, 12.0]),
            (self.rotations + self.xors, [3.0, 4.0, 5.0, 0.5]),
            (self.swaps, [1.5, 2.0, 2.5, 0.25]),
            (self.commits, [1.5, 2.5, 3.0, 12.0]),
        ] {
            for (sum, price) in energy.iter_mut().zip(prices) {
                *sum += count as f64 * price;
            }
        }
        let eligible_domains = if fixed {
            vec![domain(r)]
        } else if self.requires_electrical() {
            SpatialDomain::ELECTRICAL.to_vec()
        } else {
            SpatialDomain::ALL.to_vec()
        };
        let periods = if fixed {
            [r.clock_period_ps; 4]
        } else {
            PERIOD_PS
        };
        StageNode {
            id: r.id.0 as usize,
            name: r.name.clone(),
            eligible_domains,
            stage_energy_pj: energy,
            stage_latency_ps: periods.map(|ps| ps as f64 * slots as f64),
            words_out: 1,
        }
    }
}

pub(super) struct Work {
    pub regions: Vec<RegionProfile>,
    pub channels: Vec<ChannelProfile>,
    pub edges: Vec<DataflowEdge>,
}

impl Work {
    pub fn extract(p: &SpatialProgram) -> Result<Self, Error> {
        use ChannelOp::*;
        let traces: BTreeMap<_, _> = p.regions.iter().map(|r| (r.region, r)).collect();
        let mut channels: Vec<_> = p
            .topology
            .channels
            .iter()
            .map(|ch| ChannelProfile {
                id: ch.id,
                words: 0,
                bursts: Vec::new(),
                reverse: false,
            })
            .collect();
        let indices: BTreeMap<_, _> = channels
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id, i))
            .collect();
        let mut regions = Vec::new();
        for r in &p.topology.regions {
            let mut profile = RegionProfile {
                id: r.id,
                adds: 0,
                rotations: 0,
                xors: 0,
                swaps: 0,
                transfers: 0,
                commits: 0,
            };
            let mut previous = None;
            for &op in &traces[&r.id].ops {
                let last = previous.take();
                match op {
                    AddImm { .. } => profile.adds += 1,
                    RotlImm { .. } => profile.rotations += 1,
                    XorReg { .. } => profile.xors += 1,
                    SwapReg { .. } => profile.swaps += 1,
                    Send { channel, .. } | Unrecv { channel, .. } => {
                        profile.transfers += 1;
                        let c = &mut channels[indices[&channel]];
                        c.reverse = matches!(op, Unrecv { .. });
                        c.words += 1;
                        if last != Some(channel) {
                            c.bursts.push(0);
                        }
                        *c.bursts.last_mut().unwrap() += 1;
                        previous = Some(channel);
                    }
                    Recv { .. } | Unsend { .. } => profile.transfers += 1,
                    Commit { .. } => {
                        profile.transfers += 1;
                        profile.commits += 1;
                    }
                }
            }
            regions.push(profile);
        }
        let mut edges = Vec::new();
        for (ch, traffic) in p.topology.channels.iter().zip(&channels) {
            let (from, to) = if traffic.reverse {
                (ch.dst, ch.src)
            } else {
                (ch.src, ch.dst)
            };
            edges.push(DataflowEdge {
                src_stage: from.0 as usize,
                dst_stage: to.0 as usize,
                words_per_batch: u32::try_from(traffic.words).map_err(|_| Error::Overflow)?,
                allowed_links: LinkKind::ALL.to_vec(),
            });
        }
        Ok(Self {
            regions,
            channels,
            edges,
        })
    }

    pub fn stages(&self, p: &SpatialProgram, fixed: bool) -> Vec<StageNode> {
        let mut nodes: Vec<_> = self
            .regions
            .iter()
            .zip(&p.topology.regions)
            .map(|(profile, r)| profile.stage(r, fixed))
            .collect();
        let indices: BTreeMap<_, _> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        for e in &self.edges {
            let src = &mut nodes[indices[&e.src_stage]];
            src.words_out = src.words_out.max(e.words_per_batch);
        }
        nodes
    }
}
