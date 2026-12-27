#![doc = "Fail-closed validation, negative-zero canonicalization, and alignment guards."]

use recant_viz::VizError;
use recant_viz::spatial_dashboard::SpatialDashboard;
use recant_viz::spatial_timeline_svg::{
    ChannelOccupancy, FlowDirection, RegionOp, RegionStepEvent, SpatialTimeline,
    render_spatial_timeline_svg,
};
use recant_viz::spatial_topo_svg::{
    MAX_SPATIAL_LABEL_LEN, SpatialArch, SpatialLink, SpatialTopology, render_spatial_topo_svg,
};

fn reject_topo(change: impl FnOnce(&mut SpatialTopology)) -> VizError {
    let mut d = SpatialDashboard::demo();
    change(&mut d.topology);
    let err = render_spatial_topo_svg(&d.topology).unwrap_err();
    assert!(d.render().is_err());
    err
}

fn reject_tl(change: impl FnOnce(&mut SpatialTimeline)) -> VizError {
    let mut d = SpatialDashboard::demo();
    change(&mut d.timeline);
    let err = render_spatial_timeline_svg(&d.timeline).unwrap_err();
    assert!(d.render().is_err());
    err
}

#[test]
fn topology_rejects_empty_duplicates_unknowns_self_loops_and_zeroes() {
    assert!(matches!(
        reject_topo(|t| t.regions.clear()),
        VizError::EmptySeries("regions")
    ));
    assert!(matches!(
        reject_topo(|t| {
            let mut dup = t.regions[0].clone();
            dup.name = "UniqueName".into();
            t.regions.push(dup);
        }),
        VizError::InvalidParameter {
            field: "region.id",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| {
            let mut dup = t.regions[0].clone();
            dup.id = "unique_id".into();
            t.regions.push(dup);
        }),
        VizError::InvalidParameter {
            field: "region.name",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| {
            let mut dup = t.channels[0].clone();
            dup.name = "UniqueChan".into();
            t.channels.push(dup);
        }),
        VizError::InvalidParameter {
            field: "channel.id",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| {
            let mut dup = t.channels[0].clone();
            dup.id = "unique_ch".into();
            t.channels.push(dup);
        }),
        VizError::InvalidParameter {
            field: "channel.name",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| t.channels[0].src = "missing_src".into()),
        VizError::InvalidParameter {
            field: "channel.src",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| t.channels[0].dst = "missing_dst".into()),
        VizError::InvalidParameter {
            field: "channel.dst",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| t.channels[0].dst = t.channels[0].src.clone()),
        VizError::InvalidParameter {
            field: "channel",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| t.channels[0].capacity = 0),
        VizError::InvalidParameter {
            field: "channel.capacity",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| t.regions[0].clock_ps = 0),
        VizError::InvalidParameter {
            field: "region.clock_ps",
            ..
        }
    ));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1e-9] {
        assert!(matches!(
            reject_topo(|t| t.channels[0].pj_per_word = bad),
            VizError::InvalidParameter {
                field: "channel.pj_per_word",
                ..
            }
        ));
    }
}

#[test]
fn label_lengths_controls_and_empty_labels_fail_closed() {
    let too_long = "x".repeat(MAX_SPATIAL_LABEL_LEN + 1);
    assert!(matches!(
        reject_topo(|t| t.regions[0].name = too_long.clone()),
        VizError::InvalidParameter {
            field: "region.name",
            ..
        }
    ));
    assert!(matches!(
        reject_topo(|t| t.channels[0].elem_type = too_long.clone()),
        VizError::InvalidParameter {
            field: "channel.elem_type",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.title = too_long.clone()),
        VizError::InvalidParameter {
            field: "timeline title",
            ..
        }
    ));
    for bad in ["", "   "] {
        assert!(matches!(
            reject_topo(|t| t.title = bad.into()),
            VizError::EmptyLabel("topology title")
        ));
        assert!(matches!(
            reject_tl(|tl| tl.regions[0].name = bad.into()),
            VizError::EmptyLabel("region.name")
        ));
    }
    for bad in ["a\0b", "a\nb", "a\tb", "a\u{fffe}", "a\u{ffff}"] {
        assert!(matches!(
            reject_topo(|t| t.channels[0].name = bad.into()),
            VizError::InvalidParameter { .. }
        ));
        assert!(matches!(
            reject_tl(|tl| tl.note = bad.into()),
            VizError::InvalidParameter { .. }
        ));
        let mut d = SpatialDashboard::demo();
        d.note = bad.into();
        assert!(d.render().is_err());
    }
}

#[test]
fn timeline_rejects_empty_overflow_unknowns_unsorted_and_non_finite() {
    assert!(matches!(
        reject_tl(|tl| tl.steps.clear()),
        VizError::EmptySeries("steps")
    ));
    assert!(matches!(
        reject_tl(|tl| tl.regions.clear()),
        VizError::EmptySeries("regions")
    ));
    assert!(matches!(
        reject_tl(|tl| tl.channels.clear()),
        VizError::EmptySeries("channels")
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps[2].channel_occupancies[0].occupancy = 5),
        VizError::InvalidParameter {
            field: "channel_occupancy.occupancy",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps[1].tick = tl.steps[0].tick),
        VizError::InvalidParameter {
            field: "step.tick",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps.swap(1, 2)),
        VizError::InvalidParameter {
            field: "step.tick",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps[2].time_ps = 100.0),
        VizError::InvalidParameter {
            field: "step.time_ps",
            ..
        }
    ));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.5] {
        assert!(matches!(
            reject_tl(|tl| tl.steps[0].time_ps = bad),
            VizError::InvalidParameter {
                field: "step.time_ps",
                ..
            }
        ));
        assert!(matches!(
            reject_tl(|tl| tl.conservation.residual_pj = bad),
            VizError::InvalidParameter {
                field: "conservation.residual_pj",
                ..
            }
        ));
    }
    assert!(matches!(
        reject_tl(|tl| tl.steps[0].region_events[0].region_id = "ghost".into()),
        VizError::InvalidParameter {
            field: "region_event.region_id",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps[0].region_events[0].channel_id = Some("ghost".into())),
        VizError::InvalidParameter {
            field: "region_event.channel_id",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps[0].channel_occupancies[0].channel_id = "ghost".into()),
        VizError::InvalidParameter {
            field: "channel_occupancy.channel_id",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps[0].region_events.push(RegionStepEvent {
            region_id: "producer".into(),
            op: RegionOp::Idle,
            channel_id: None,
        })),
        VizError::InvalidParameter {
            field: "region_event.region_id",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| tl.steps[0].channel_occupancies.push(ChannelOccupancy {
            channel_id: "ch_wdm_in".into(),
            occupancy: 0,
            stalled: false,
        })),
        VizError::InvalidParameter {
            field: "channel_occupancy.channel_id",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| {
            tl.steps[0].direction = FlowDirection::Forward;
            tl.steps[0].region_events[0].op = RegionOp::Unrecv;
        }),
        VizError::InvalidParameter {
            field: "region_event.op",
            ..
        }
    ));
    assert!(matches!(
        reject_tl(|tl| {
            tl.steps[10].direction = FlowDirection::Reverse;
            tl.steps[10].region_events[0].op = RegionOp::Commit;
        }),
        VizError::InvalidParameter {
            field: "region_event.op",
            ..
        }
    ));
}

#[test]
fn dashboard_rejects_topology_timeline_mismatch_and_canonicalizes_negative_zero() {
    let mut bad_arch = SpatialDashboard::demo();
    bad_arch.timeline.regions[0].arch = SpatialArch::Native;
    assert!(bad_arch.render().is_err());

    let mut bad_cap = SpatialDashboard::demo();
    bad_cap.timeline.channels[0].capacity = 8;
    assert!(bad_cap.render().is_err());

    let mut bad_link = SpatialDashboard::demo();
    bad_link.timeline.channels[0].link = SpatialLink::SyncWire;
    assert!(bad_link.render().is_err());

    let mut clean = SpatialDashboard::demo();
    clean.topology.channels[0].pj_per_word = 0.0;
    clean.timeline.steps[0].time_ps = 0.0;
    clean.timeline.conservation.residual_pj = 0.0;
    let expected = clean.render().unwrap();

    let mut neg_zero = clean.clone();
    neg_zero.topology.channels[0].pj_per_word = -0.0;
    neg_zero.timeline.steps[0].time_ps = -0.0;
    neg_zero.timeline.conservation.residual_pj = -0.0;
    let actual = neg_zero.render().unwrap();

    assert_eq!(expected, actual);
    assert!(!actual.topo_svg.contains("-0.0"));
    assert!(!actual.timeline_svg.contains("-0.0"));
    assert!(!actual.json.contains("-0.0"));
    assert!(!actual.html.contains("-0.0"));
    super::strict_verify(&actual);
}

#[test]
fn timeline_rejects_channel_operations_on_the_wrong_endpoint() {
    use RegionOp::*;
    for (op, wrong) in [
        (Send, "filter"),
        (SendStall, "filter"),
        (Unsend, "filter"),
        (Recv, "producer"),
        (RecvStall, "producer"),
        (Unrecv, "producer"),
        (Commit, "producer"),
        (Idle, "producer"),
        (Compute, "filter"),
        (Send, "sink"),
    ] {
        let err = reject_tl(|tl| {
            let step = &mut tl.steps[0];
            step.direction = if matches!(op, Unsend | Unrecv) {
                FlowDirection::Reverse
            } else {
                FlowDirection::Forward
            };
            step.region_events = vec![RegionStepEvent {
                region_id: wrong.into(),
                op,
                channel_id: Some("ch_wdm_in".into()),
            }];
        });
        assert!(
            matches!(
                err,
                VizError::InvalidParameter {
                    field: "region_event.channel_id",
                    ..
                }
            ),
            "{op:?}"
        );
    }
}
