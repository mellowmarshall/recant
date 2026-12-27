use super::SpatialBridgeError;
use crate::hetero_bridge::{IslandSpec, IslandTech};
use crate::spatial_fabric::region::{Move, RegionImage, RegionPlan, Slot};
use crate::spatial_fabric::{
    SpatialChannel, SpatialFabricError, SpatialFabricExecutor, SpatialLinkKind, SpatialLinkSpec,
};
use recant_mir::spatial::{ChannelId, ChannelOp, LinkKind, SpatialProgram, SpatialState, wf};
use recant_mir::target::TargetArch;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Validated declarations and dense, directly executable fabric slots.
/// Physical channel order follows topology order, independent of trace order.
#[derive(Clone, Debug)]
pub struct BridgedSpatialNetwork {
    program: SpatialProgram,
    islands: Vec<IslandSpec>,
    channels: Vec<SpatialChannel>,
    slots: Vec<Arc<[Slot]>>,
    ports: Vec<usize>,
    pub(super) reversed: BTreeSet<ChannelId>,
    pub(super) exports: BTreeMap<(usize, usize), ChannelId>,
}

impl BridgedSpatialNetwork {
    /// Original keys, architecture, trace permissions and effective periods.
    pub fn program(&self) -> &SpatialProgram {
        &self.program
    }

    /// Physical clock and price for each region in topology order.
    pub fn islands(&self) -> &[IslandSpec] {
        &self.islands
    }

    /// Links oriented from the actual launcher to the actual receiver.
    pub fn channels(&self) -> &[SpatialChannel] {
        &self.channels
    }

    /// Replace all periods in topology order atomically. Rebind receiver
    /// clocks as well as the local edges and any wire synchronizers.
    pub fn override_clock_periods(&mut self, periods_ps: &[u64]) -> Result<(), SpatialBridgeError> {
        if periods_ps.len() != self.islands.len() {
            return Err(SpatialFabricError::Invalid("clock count").into());
        }
        let mut p = self.program.clone();
        for (region, &period) in p.topology.regions.iter_mut().zip(periods_ps) {
            region.clock_period_ps = period;
        }
        *self = lower_mir_to_fabric(&p)?;
        Ok(())
    }

    /// Inverse traces launch at the logical head. Reversing the physical
    /// image makes FIFO order and credit handling identical in both cases.
    pub(super) fn orient(&self, id: ChannelId, mut words: Vec<u32>) -> Vec<u32> {
        if self.reversed.contains(&id) {
            words.reverse();
        }
        words
    }

    pub(super) fn machine(
        &self,
        initial: &SpatialState,
    ) -> Result<SpatialFabricExecutor, SpatialBridgeError> {
        let t = &self.program.topology;
        let programs = t
            .regions
            .iter()
            .enumerate()
            .map(|(i, r)| RegionPlan {
                slots: self.slots[i].clone(),
                ports: self.ports[i],
                registers: initial.registers[&r.id].clone(),
            })
            .collect();
        let resident = t
            .channels
            .iter()
            .map(|ch| self.orient(ch.id, initial.channels[&ch.id].iter().copied().collect()))
            .collect();
        let widths = t.channels.iter().map(|ch| ch.word_bits).collect();
        let image = RegionImage {
            programs,
            resident,
            widths,
        };
        Ok(SpatialFabricExecutor::from_regions(
            self.islands.clone(),
            image,
            &self.channels,
        )?)
    }
}

/// The physical fabric has two electrical operating points. PISA-T uses
/// S2LAL, native host and adiabatic targets use the 2LAL electrical proxy.
/// The exact logical architecture remains in the checked program.
fn tech(arch: TargetArch) -> IslandTech {
    match arch {
        TargetArch::PisaT => IslandTech::AdiabaticS2Lal,
        TargetArch::Adiabatic2Lal | TargetArch::NativeHost => IslandTech::Adiabatic2Lal,
        TargetArch::OpticalMzi => IslandTech::PhotonicMzi,
    }
}

fn kind(link: LinkKind) -> SpatialLinkKind {
    match link {
        LinkKind::SyncWire => SpatialLinkKind::SyncWire,
        LinkKind::HybridBond => SpatialLinkKind::HybridBond,
        LinkKind::SerDes => SpatialLinkKind::SerDes,
        LinkKind::OpticalWdm => SpatialLinkKind::OpticalWdm,
    }
}

/// Validate first, then bind stable MIR keys to dense slots and SPSC ports.
/// MIR forbids mixing forward and inverse traffic on a single FIFO.
pub fn lower_mir_to_fabric(
    program: &SpatialProgram,
) -> Result<BridgedSpatialNetwork, SpatialBridgeError> {
    wf::check(program)?;
    let t = &program.topology;
    let ranks: BTreeMap<_, _> = t
        .regions
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id, i))
        .collect();
    let ids: BTreeMap<_, _> = t
        .channels
        .iter()
        .enumerate()
        .map(|(i, ch)| (ch.id, i))
        .collect();
    let islands: Vec<_> = t
        .regions
        .iter()
        .map(|r| {
            let mut spec = tech(r.arch).island(&r.name);
            spec.clock.period_ps = r.clock_period_ps;
            spec
        })
        .collect();
    let reversed: BTreeSet<_> = program
        .regions
        .iter()
        .flat_map(|b| &b.ops)
        .filter_map(|op| match op {
            ChannelOp::Unsend { channel, .. } | ChannelOp::Unrecv { channel, .. } => Some(*channel),
            _ => None,
        })
        .collect();
    let mut ports = vec![0; islands.len()];
    let mut allocate = |id| {
        let i = ranks[&id];
        let port = ports[i];
        ports[i] += 1;
        (i, port)
    };
    let channels: Vec<_> = t
        .channels
        .iter()
        .map(|ch| {
            let mut from = allocate(ch.src);
            let mut to = allocate(ch.dst);
            if reversed.contains(&ch.id) {
                std::mem::swap(&mut from, &mut to);
            }
            SpatialChannel {
                from,
                to,
                spec: SpatialLinkSpec::default_for(kind(ch.link), ch.capacity),
            }
        })
        .collect();
    let mut exports = BTreeMap::new();
    let mut slots = vec![Arc::from([]); islands.len()];
    for body in &program.regions {
        let i = ranks[&body.region];
        let transfer = |id, action| {
            let link = ids[&id];
            let ch = channels[link];
            let peer = if ch.from.0 == i { ch.to.0 } else { ch.from.0 };
            Slot::Transfer {
                link,
                bits: t.channels[link].word_bits,
                peer_ps: islands[peer].clock.period_ps,
                action,
            }
        };
        slots[i] = body
            .ops
            .iter()
            .map(|&op| {
                use ChannelOp::*;
                match op {
                    Send { channel, reg } | Unrecv { channel, reg } => {
                        transfer(channel, Move::Push(reg))
                    }
                    Recv { channel, reg } | Unsend { channel, reg } => {
                        transfer(channel, Move::Pop(reg))
                    }
                    Commit { channel } => {
                        let port = channels[ids[&channel]].to;
                        exports.insert(port, channel);
                        transfer(channel, Move::Export(port.1))
                    }
                    AddImm { reg, imm } => Slot::Add(reg, imm),
                    XorReg { dst, src } => Slot::Xor(dst, src),
                    SwapReg { a, b } => Slot::Swap(a, b),
                    RotlImm { reg, bits } => Slot::Rotate(reg, bits),
                }
            })
            .collect();
    }
    Ok(BridgedSpatialNetwork {
        program: program.clone(),
        islands,
        channels,
        slots,
        ports,
        reversed,
        exports,
    })
}
