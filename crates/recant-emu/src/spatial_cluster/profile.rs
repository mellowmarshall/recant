use super::{
    ChannelId, ClusterChannelSpec, ClusterError, ClusterLinkKind, IslandAction, IslandId,
    IslandSpec, ProfileArch, SpatialClusterSpec,
};
use crate::encoding::decode;
use crate::profile::OpcodeClass;
use crate::profile_stack::StackPath;
use std::collections::BTreeMap;
use std::sync::Arc;

/// `[I]` UNCALIBRATED relative work and logical time for one clock domain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandProfile {
    /// Island label.
    pub name: String,
    /// Target model.
    pub arch: ProfileArch,
    /// Local edge spacing.
    pub clock_period_ps: u64,
    /// Final local edge after waiting for data and ring credits.
    pub finish_ps: u128,
    /// Completed PISA-T instructions, excluding HALT.
    pub steps: u64,
    /// Words launched.
    pub sends: u64,
    /// Words received into registers.
    pub receives: u64,
    /// Words consumed at the horizon.
    pub commits: u64,
    /// Dynamic instruction cost.
    pub compute_cost: u128,
    /// Local transport and endpoint conversion cost.
    pub channel_cost: u128,
    pc_counts: BTreeMap<u32, u64>,
}

impl IslandProfile {
    pub(super) fn record_pc(&mut self, pc: u32) {
        *self.pc_counts.entry(pc).or_default() += 1;
        self.steps += 1;
    }
}

/// `[I]` UNCALIBRATED relative work on both ends of one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkProfile {
    /// Channel declaration, including endpoints and width.
    pub channel: ClusterChannelSpec,
    /// Words launched, including words still in flight.
    pub sends: u64,
    /// Words received into registers.
    pub receives: u64,
    /// Words committed instead of received.
    pub commits: u64,
    /// Electrical to optical or optical to electrical endpoint events.
    pub conversions: u64,
    /// Transport cost excluding optical conversion.
    pub transfer_cost: u128,
    /// Additional conversion cost.
    pub eoe_cost: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Frame {
    pub arch: ProfileArch,
    pub count: u64,
    pub cost: u128,
}

/// A forest of exclusive leaf costs. Its roots are independently clocked islands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterProfile {
    /// Counts and costs in island ID order.
    pub islands: BTreeMap<IslandId, IslandProfile>,
    /// Counts and costs in channel ID order.
    pub links: BTreeMap<ChannelId, LinkProfile>,
    pub(super) leaves: BTreeMap<StackPath, Frame>,
}

/// `[I]` UNCALIBRATED relative units per endpoint. Scale the MIR spatial link
/// ratios to one unit for a 32-bit hybrid bond. SerDes includes its electrical
/// transceiver. Each change of optical domain adds a separate conversion.
fn endpoint_cost(ch: &ClusterChannelSpec, arch: ProfileArch) -> (u128, u128) {
    use ClusterLinkKind::*;
    let weight = match ch.link {
        SyncWire => 2,
        HybridBond => 1,
        SerDes => 125,
        OpticalWdm => 5,
    };
    let conversion = (arch == ProfileArch::Optical) != (ch.link == OpticalWdm);
    let scale = |units: u128| (units * u128::from(ch.word_bits)).div_ceil(32);
    (scale(weight), if conversion { scale(20) } else { 0 })
}

impl ClusterProfile {
    pub(super) fn new(spec: &SpatialClusterSpec) -> Self {
        let mut islands = BTreeMap::new();
        for island in &spec.islands {
            islands.insert(
                island.id,
                IslandProfile {
                    name: island.name.clone(),
                    arch: island.arch,
                    clock_period_ps: island.clock_period_ps,
                    finish_ps: 0,
                    steps: 0,
                    sends: 0,
                    receives: 0,
                    commits: 0,
                    compute_cost: 0,
                    channel_cost: 0,
                    pc_counts: BTreeMap::new(),
                },
            );
        }
        let mut links = BTreeMap::new();
        for ch in &spec.channels {
            links.insert(
                ch.id,
                LinkProfile {
                    channel: ch.clone(),
                    sends: 0,
                    receives: 0,
                    commits: 0,
                    conversions: 0,
                    transfer_cost: 0,
                    eoe_cost: 0,
                },
            );
        }
        Self {
            islands,
            links,
            leaves: BTreeMap::new(),
        }
    }

    /// Start at the first local edge with data or credit, then spend one
    /// local cycle per completed instruction or bridge action.
    pub(super) fn advance(
        &mut self,
        island: &IslandSpec,
        cycles: u64,
        ready: u128,
    ) -> Result<u128, ClusterError> {
        let row = self.islands.get_mut(&island.id).unwrap();
        let period = u128::from(row.clock_period_ps);
        let start = row.finish_ps.max(ready).div_ceil(period);
        row.finish_ps = start
            .checked_add(u128::from(cycles))
            .and_then(|edge| edge.checked_mul(period))
            .ok_or(ClusterError::ClockOverflow(island.id))?;
        Ok(row.finish_ps)
    }

    pub(super) fn transfer(
        &mut self,
        island: &IslandSpec,
        ch: &ClusterChannelSpec,
        op: IslandAction,
        available: &mut u128,
    ) -> Result<(), ClusterError> {
        *available = self.advance(island, 1, *available)?;
        let row = self.links.get_mut(&ch.id).unwrap();
        match op {
            IslandAction::Send { .. } => row.sends += 1,
            IslandAction::Recv { .. } => row.receives += 1,
            IslandAction::Commit { .. } => row.commits += 1,
            _ => unreachable!("not a channel action"),
        }
        Ok(())
    }

    fn leaf(&mut self, id: IslandId, mut path: StackPath, count: u64, cost: u128) {
        if count == 0 {
            return;
        }
        let island = &self.islands[&id];
        let arch = island.arch;
        path.insert(
            0,
            Arc::from(format!("island:{}({})", island.name, arch.name())),
        );
        let frame = self.leaves.entry(path).or_insert(Frame {
            arch,
            count: 0,
            cost: 0,
        });
        frame.count += count;
        frame.cost += cost;
    }

    fn compute(&mut self, island: &IslandSpec) {
        let weights = island.arch.model().weights();
        let spans: BTreeMap<_, _> = island.procedures.iter().map(|s| (s.start_pc, s)).collect();
        let row = self.islands.get_mut(&island.id).unwrap();
        for (pc, count) in std::mem::take(&mut row.pc_counts) {
            let instr = decode(island.program[pc as usize]);
            let cost = u128::from(weights[OpcodeClass::of(instr) as usize]) * u128::from(count);
            let mut path = Vec::new();
            if let Some((_, span)) = spans.range(..=pc).next_back()
                && span.contains(pc)
                && span.name != "main"
            {
                path.push(Arc::from(format!("proc:{}", span.name)));
            }
            path.push(Arc::from("compute"));
            path.push(Arc::from(instr.mnemonic()));
            self.leaf(island.id, path, count, cost);
            self.islands.get_mut(&island.id).unwrap().compute_cost += cost;
        }
    }

    fn endpoint(&mut self, ch: &ClusterChannelSpec, id: IslandId, action: &str, count: u64) {
        let island = self.islands.get_mut(&id).unwrap();
        let (base, conversion) = endpoint_cost(ch, island.arch);
        let cost = base * u128::from(count);
        let eoe = conversion * u128::from(count);
        island.channel_cost += cost + eoe;
        let link = self.links.get_mut(&ch.id).unwrap();
        link.transfer_cost += cost;
        link.eoe_cost += eoe;
        let channel: Arc<str> = Arc::from(format!("channel:{}({})", ch.name, ch.link.name()));
        if conversion > 0 {
            link.conversions += count;
            self.leaf(id, vec![channel.clone(), Arc::from("eoe")], count, eoe);
        }
        self.leaf(id, vec![channel, Arc::from(action)], count, cost);
    }

    pub(super) fn finish(&mut self, spec: &SpatialClusterSpec) {
        for island in &spec.islands {
            self.compute(island);
        }
        for ch in &spec.channels {
            let row = &self.links[&ch.id];
            let (sends, receives, commits) = (row.sends, row.receives, row.commits);
            self.islands.get_mut(&ch.src).unwrap().sends += sends;
            let dst = self.islands.get_mut(&ch.dst).unwrap();
            dst.receives += receives;
            dst.commits += commits;
            self.endpoint(ch, ch.src, "send", sends);
            self.endpoint(ch, ch.dst, "recv", receives);
            self.endpoint(ch, ch.dst, "commit", commits);
        }
    }

    /// Completed PISA-T instructions across all islands.
    pub fn total_steps(&self) -> u64 {
        self.islands.values().map(|i| i.steps).sum()
    }

    /// `[I]` UNCALIBRATED relative units across all leaves.
    pub fn total_cost(&self) -> u128 {
        self.leaves.values().map(|frame| frame.cost).sum()
    }
}
