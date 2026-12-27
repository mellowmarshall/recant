#![doc = "Canonical Edition 2028 four-region heterogeneous spatial pipeline demonstration."]

use super::SpatialDashboard;
use crate::ProvenanceTag;
use crate::spatial_timeline_svg::{
    ChannelOccupancy, ConservationCheck, FlowDirection, RegionOp, RegionStepEvent, SpatialTimeline,
    TimelineChannel, TimelineRegion, TimelineStep,
};
use crate::spatial_topo_svg::{
    SpatialArch, SpatialChannelEdge, SpatialLink, SpatialRegionNode, SpatialTopology,
};

fn demo_topology() -> SpatialTopology {
    SpatialTopology {
        title: "Edition 2028 Spatial Topology · 4-Region Heterogeneous Pipeline".into(),
        note: "2LAL -> Optical -> S2LAL -> RTWO over wdm, hybrid_bond, serdes, and wire with COMMIT sink."
            .into(),
        provenance: ProvenanceTag::UncalibratedAnalytical,
        regions: vec![
            SpatialRegionNode {
                id: "producer".into(),
                name: "Producer".into(),
                arch: SpatialArch::Lal2,
                clock_ps: 500,
                local_words: 32,
            },
            SpatialRegionNode {
                id: "filter".into(),
                name: "Filter".into(),
                arch: SpatialArch::Optical,
                clock_ps: 200,
                local_words: 16,
            },
            SpatialRegionNode {
                id: "accumulator".into(),
                name: "Accumulator".into(),
                arch: SpatialArch::S2Lal,
                clock_ps: 400,
                local_words: 64,
            },
            SpatialRegionNode {
                id: "sink".into(),
                name: "Sink".into(),
                arch: SpatialArch::Rtwo,
                clock_ps: 250,
                local_words: 24,
            },
        ],
        channels: vec![
            SpatialChannelEdge {
                id: "ch_wdm_in".into(),
                name: "WdmFeed".into(),
                src: "producer".into(),
                dst: "filter".into(),
                elem_type: "Q15Frame".into(),
                capacity: 4,
                link: SpatialLink::OpticalWdm,
                eoe_conversions: 2,
                pj_per_word: 0.42,
                has_commit_horizon: false,
            },
            SpatialChannelEdge {
                id: "ch_hb_mid".into(),
                name: "HybridBridge".into(),
                src: "filter".into(),
                dst: "accumulator".into(),
                elem_type: "FilteredWord".into(),
                capacity: 4,
                link: SpatialLink::HybridBond,
                eoe_conversions: 1,
                pj_per_word: 0.08,
                has_commit_horizon: false,
            },
            SpatialChannelEdge {
                id: "ch_serdes_out".into(),
                name: "CommitEgress".into(),
                src: "accumulator".into(),
                dst: "sink".into(),
                elem_type: "AccumSum".into(),
                capacity: 2,
                link: SpatialLink::SerDes,
                eoe_conversions: 0,
                pj_per_word: 0.35,
                has_commit_horizon: true,
            },
            SpatialChannelEdge {
                id: "ch_wire_ctrl".into(),
                name: "PhaseSync".into(),
                src: "producer".into(),
                dst: "accumulator".into(),
                elem_type: "PhaseToken".into(),
                capacity: 2,
                link: SpatialLink::SyncWire,
                eoe_conversions: 0,
                pj_per_word: 0.03,
                has_commit_horizon: false,
            },
        ],
    }
}

fn demo_timeline(topo: &SpatialTopology) -> SpatialTimeline {
    use FlowDirection::{Forward, Reverse};
    use RegionOp::{Commit, Compute, Idle, Recv, RecvStall, Send, SendStall, Unrecv, Unsend};

    let regions = topo
        .regions
        .iter()
        .map(|r| TimelineRegion {
            id: r.id.clone(),
            name: r.name.clone(),
            arch: r.arch,
        })
        .collect();
    let channels: Vec<_> = topo
        .channels
        .iter()
        .map(|c| TimelineChannel {
            id: c.id.clone(),
            name: c.name.clone(),
            src: c.src.clone(),
            dst: c.dst.clone(),
            capacity: c.capacity,
            link: c.link,
        })
        .collect();

    let wdm = Some(0);
    let hb = Some(1);
    let sd = Some(2);
    let wire = Some(3);
    let idle = (Idle, None);
    let compute = (Compute, None);
    let schedule = [
        (
            Forward,
            [(Send, wdm), idle, (RecvStall, hb), (RecvStall, sd)],
        ),
        (Forward, [(Send, wire), (Recv, wdm), idle, idle]),
        (Forward, [(Send, wire), (Send, hb), idle, idle]),
        (Forward, [(SendStall, wire), compute, (Recv, hb), idle]),
        (Forward, [idle, idle, (Send, sd), idle]),
        (Forward, [idle, idle, (Send, sd), (Commit, sd)]),
        (Forward, [idle, idle, (Recv, wire), (Commit, sd)]),
        (Reverse, [idle, idle, (Unrecv, wire), idle]),
        (Reverse, [(Unsend, wire), compute, (Unrecv, hb), idle]),
        (Reverse, [(Unsend, wire), (Unsend, hb), idle, idle]),
        (Reverse, [idle, (Unrecv, wdm), idle, idle]),
        (Reverse, [(Unsend, wdm), idle, idle, idle]),
    ];
    let mut fifos: Vec<_> = topo
        .channels
        .iter()
        .map(|ch| ChannelOccupancy {
            channel_id: ch.id.clone(),
            occupancy: 0,
            stalled: false,
        })
        .collect();
    let (mut forward_tokens, mut reverse_tokens, mut committed_tokens) = (0, 0, 0);
    let mut steps = Vec::with_capacity(schedule.len());
    for (tick, (direction, ops)) in schedule.into_iter().enumerate() {
        for fifo in &mut fifos {
            fifo.stalled = false;
        }
        let mut region_events = Vec::with_capacity(ops.len());
        for (region, (op, channel)) in topo.regions.iter().zip(ops) {
            let channel_id = channel.map(|index: usize| {
                let fifo = &mut fifos[index];
                let capacity = topo.channels[index].capacity;
                match op {
                    Send | Unrecv => {
                        assert!(fifo.occupancy < capacity);
                        fifo.occupancy += 1;
                        forward_tokens += u64::from(op == Send);
                    }
                    Recv | Unsend | Commit => {
                        assert!(fifo.occupancy > 0);
                        fifo.occupancy -= 1;
                        reverse_tokens += u64::from(op == Unsend);
                        committed_tokens += u64::from(op == Commit);
                    }
                    SendStall => assert_eq!(fifo.occupancy, capacity),
                    RecvStall => assert_eq!(fifo.occupancy, 0),
                    Idle | Compute => unreachable!(),
                }
                fifo.stalled |= op.is_stall();
                fifo.channel_id.clone()
            });
            region_events.push(RegionStepEvent {
                region_id: region.id.clone(),
                op,
                channel_id,
            });
        }
        steps.push(TimelineStep {
            tick: tick as u64,
            time_ps: tick as f64 * 250.0,
            direction,
            region_events,
            channel_occupancies: fifos.clone(),
        });
    }
    let residual_words = fifos.iter().map(|fifo| u64::from(fifo.occupancy)).sum();
    SpatialTimeline {
        title: "Kahn-Reversible Token Flow & Bounded FIFO Occupancy".into(),
        note: "Forward (send/recv/commit) and reverse (unrecv/unsend) tracks with bounded FIFO stalls."
            .into(),
        provenance: ProvenanceTag::UncalibratedAnalytical,
        regions,
        channels,
        steps,
        conservation: ConservationCheck {
            forward_tokens,
            reverse_tokens,
            committed_tokens,
            residual_words,
            residual_pj: 0.0,
            bit_conserved: forward_tokens == reverse_tokens + committed_tokens && residual_words == 0,
        },
    }
}

impl SpatialDashboard {
    /// Canonical Edition 2028 four-region pipeline (`Producer@2lal -> Filter@optical ->
    /// Accumulator@s2lal -> Sink@rtwo`) exercising `wdm`, `hybrid_bond`, `serdes`, and `wire`.
    pub fn demo() -> Self {
        let topology = demo_topology();
        let timeline = demo_timeline(&topology);
        Self {
            note: concat!(
                "Edition 2028 spatial showcase: Producer (2LAL) -> Filter (Optical) ",
                "-> Accumulator (S2LAL) -> Sink (RTWO) across wdm, hybrid_bond, serdes, and wire ",
                "SPSC channels with a Sink COMMIT horizon and zero-residual Kahn reversal."
            )
            .into(),
            topology,
            timeline,
        }
    }
}
