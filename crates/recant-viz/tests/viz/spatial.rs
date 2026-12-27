#![doc = "Verify Edition 2028 spatial topology, Kahn timeline, HTML5 dashboard, and strict JSON."]

mod geometry;
mod guards;
mod live;
mod replay;

mod verify;
use verify::strict_verify;

use recant_viz::ProvenanceTag;
use recant_viz::spatial_dashboard::SpatialDashboard;
use recant_viz::spatial_timeline_svg::{
    ChannelOccupancy, ConservationCheck, FlowDirection, RegionOp, RegionStepEvent, SpatialTimeline,
    TimelineChannel, TimelineRegion, TimelineStep, render_spatial_timeline_svg,
};
use recant_viz::spatial_topo_svg::{
    SpatialArch, SpatialChannelEdge, SpatialLink, SpatialRegionNode, SpatialTopology,
    render_spatial_topo_svg,
};

use crate::expect::{Expect, check};
use crate::xml::{El, parse};

fn assert_svg_root(doc: &str, expected_view: &str, expected_prov: &str) -> El {
    let root = parse(doc).unwrap();
    assert_eq!(root.name, "svg");
    assert_eq!(root.attr("data-view"), Some(expected_view));
    assert_eq!(root.attr("data-provenance"), Some(expected_prov));
    assert!(root.find("text").iter().any(|el| el.text == expected_prov));
    root
}

#[test]
fn canonical_topology_checks_all_datums_fabrics_stream_labels_and_commit_badge() {
    let demo = SpatialDashboard::demo();
    let svg = render_spatial_topo_svg(&demo.topology).unwrap();
    let root = assert_svg_root(&svg, "spatial-topology", "[I] UNCALIBRATED");

    let mut want = Expect::new();
    let expected_regions = [
        ("producer", "2lal", 500.0, 32.0),
        ("filter", "optical", 200.0, 16.0),
        ("accumulator", "s2lal", 400.0, 64.0),
        ("sink", "rtwo", 250.0, 24.0),
    ];
    for (i, &(_, _, clk, words)) in expected_regions.iter().enumerate() {
        want.insert(("region-clock-ps".into(), i), clk);
        want.insert(("region-local-words".into(), i), words);
    }
    let expected_channels = [
        (
            "ch_wdm_in",
            "wdm",
            "Stream<Q15Frame, 4>",
            4.0,
            2.0,
            0.42,
            false,
        ),
        (
            "ch_wire_ctrl",
            "wire",
            "Stream<PhaseToken, 2>",
            2.0,
            0.0,
            0.03,
            false,
        ),
        (
            "ch_hb_mid",
            "hybrid_bond",
            "Stream<FilteredWord, 4>",
            4.0,
            1.0,
            0.08,
            false,
        ),
        (
            "ch_serdes_out",
            "serdes",
            "Stream<AccumSum, 2>",
            2.0,
            0.0,
            0.35,
            true,
        ),
    ];
    for (i, &(_, _, _, cap, eoe, pj, _)) in expected_channels.iter().enumerate() {
        want.insert(("channel-pj-per-word".into(), i), pj);
        want.insert(("channel-capacity".into(), i), cap);
        want.insert(("channel-eoe".into(), i), eoe);
    }
    check(&root, &want);

    let texts: Vec<&str> = root
        .find("text")
        .into_iter()
        .map(|t| t.text.as_str())
        .collect();
    for &(_, _, stream, _, _, _, _) in &expected_channels {
        assert!(texts.contains(&stream), "missing {stream}");
    }
    assert!(texts.contains(&"EOE ×2"));
    assert!(texts.contains(&"EOE ×1"));
    assert!(texts.contains(&"COMMIT"));
    assert_eq!(
        root.find("g")
            .into_iter()
            .filter(|g| g.attr("data-commit-badge") == Some("true"))
            .count(),
        1
    );
    assert_eq!(
        root.find("g")
            .into_iter()
            .filter(|g| g.attr("data-eoe-badge") == Some("true"))
            .count(),
        2
    );
}

#[test]
fn canonical_timeline_checks_forward_reverse_stalls_occupancy_and_conservation() {
    let demo = SpatialDashboard::demo();
    let svg = render_spatial_timeline_svg(&demo.timeline).unwrap();
    let root = assert_svg_root(&svg, "spatial-timeline", "[I] UNCALIBRATED");

    let mut want = Expect::new();
    want.insert(("conservation-residual-pj".into(), 0), 0.0);
    want.insert(("conservation-residual-words".into(), 0), 0.0);
    for (s_idx, st) in demo.timeline.steps.iter().enumerate() {
        want.insert(("step-time-ps".into(), s_idx), st.time_ps);
        for r in &demo.timeline.regions {
            let op = st
                .region_events
                .iter()
                .find(|ev| ev.region_id == r.id)
                .map_or(RegionOp::Idle, |ev| ev.op);
            want.insert((format!("region-op-{}", r.id), s_idx), f64::from(op.code()));
        }
        for occ in &st.channel_occupancies {
            want.insert(
                (format!("fifo-occ-{}", occ.channel_id), s_idx),
                f64::from(occ.occupancy),
            );
        }
    }
    check(&root, &want);

    let ops: Vec<_> = root
        .find("rect")
        .into_iter()
        .filter_map(|el| el.attr("data-op"))
        .collect();
    for required in [
        "send",
        "recv",
        "commit",
        "unrecv",
        "unsend",
        "send_stall",
        "recv_stall",
    ] {
        assert!(ops.contains(&required), "missing op {required}");
    }
    let stall_bands: Vec<_> = root
        .find("rect")
        .into_iter()
        .filter(|el| el.attr("data-stall-band").is_some())
        .collect();
    assert_eq!(stall_bands.len(), 3);
    assert!(
        root.find("text")
            .iter()
            .any(|t| t.text.contains("ZERO-RESIDUAL"))
    );
    assert!(
        root.find("text")
            .iter()
            .any(|t| t.text.contains("BIT-CONSERVED"))
    );
    assert!(
        root.find("text")
            .iter()
            .any(|t| t.text.ends_with("fwd 6 / rev 4 / commit 2"))
    );
}

#[test]
fn dashboard_is_self_contained_deterministic_and_permutation_invariant() {
    let mut d = SpatialDashboard::demo();
    let out = d.render().unwrap();
    assert_eq!(out, d.render().unwrap());
    assert_eq!(out.topo_svg, render_spatial_topo_svg(&d.topology).unwrap());
    assert_eq!(
        out.timeline_svg,
        render_spatial_timeline_svg(&d.timeline).unwrap()
    );
    assert!(out.html.starts_with("<!DOCTYPE html>"));
    assert!(out.html.contains(&out.topo_svg));
    assert!(out.html.contains(&out.timeline_svg));
    assert!(
        out.html
            .contains("<strong class=\"prov\">[I] UNCALIBRATED</strong>")
    );
    assert!(
        out.html
            .contains("<span class=\"anchor\">[I] Analytical Edition 2028 spatial model</span>")
    );

    let stripped = out.html.replace("xmlns=\"http://www.w3.org/2000/svg\"", "");
    for forbidden in [
        "http:",
        "https:",
        "<script",
        "href=",
        "src=",
        "url(",
        "@font-face",
    ] {
        assert!(!stripped.contains(forbidden), "forbidden token {forbidden}");
    }
    strict_verify(&out);

    d.topology.regions.reverse();
    d.topology.channels.reverse();
    for step in &mut d.timeline.steps {
        step.region_events.reverse();
        step.channel_occupancies.reverse();
    }
    assert_eq!(out, d.render().unwrap());
}

#[test]
fn hostile_xml_and_html_text_is_fully_escaped_and_round_trips() {
    let mut d = SpatialDashboard::demo();
    let hostile = r#"</template><script>&"'\ Ω"#;
    replay::rename_ids(&mut d, hostile, hostile);
    d.note = hostile.into();
    d.topology.title = hostile.into();
    d.topology.note = hostile.into();
    d.topology.regions[0].name = hostile.into();
    d.topology.channels[0].name = hostile.into();
    d.topology.channels[0].elem_type = hostile.into();
    d.timeline.title = hostile.into();
    d.timeline.note = hostile.into();
    d.timeline.regions[0].name = hostile.into();
    d.timeline.channels[0].name = hostile.into();

    let out = d.render().unwrap();
    let escaped = "&lt;/template&gt;&lt;script&gt;&amp;&quot;&#39;";
    assert!(out.topo_svg.contains(escaped));
    assert!(out.timeline_svg.contains(escaped));
    assert!(!out.html.contains("<script"));
    assert!(!out.json.contains(['<', '>', '&']));
    assert!(out.json.contains(r#"\u003cscript\u003e\u0026\"'\\"#));
    strict_verify(&out);
}

#[test]
fn all_six_architectures_calibrated_tag_and_edge_shapes_render_cleanly() {
    let regions: Vec<_> = SpatialArch::ALL
        .iter()
        .enumerate()
        .map(|(i, &arch)| SpatialRegionNode {
            id: format!("r{i}"),
            name: format!("Region-{i}"),
            arch,
            clock_ps: 100 + i as u64 * 50,
            local_words: 8 * (i as u64 + 1),
        })
        .collect();
    let channels = vec![
        SpatialChannelEdge {
            id: "c0".into(),
            name: "Link0".into(),
            src: "r0".into(),
            dst: "r1".into(),
            elem_type: "Word".into(),
            capacity: 2,
            link: SpatialLink::SyncWire,
            eoe_conversions: 0,
            pj_per_word: 0.0,
            has_commit_horizon: false,
        },
        SpatialChannelEdge {
            id: "c1".into(),
            name: "Feedback".into(),
            src: "r1".into(),
            dst: "r0".into(),
            elem_type: "Ack".into(),
            capacity: 1,
            link: SpatialLink::HybridBond,
            eoe_conversions: 0,
            pj_per_word: 0.05,
            has_commit_horizon: false,
        },
    ];
    let topo = SpatialTopology {
        title: "All-Arch Calibrated Topology".into(),
        note: "Covers all six SpatialArch families and a cyclic feedback pair.".into(),
        provenance: ProvenanceTag::CalibratedSim,
        regions,
        channels,
    };
    let svg = render_spatial_topo_svg(&topo).unwrap();
    let root = assert_svg_root(&svg, "spatial-topology", "[S] CALIBRATED");
    for arch in SpatialArch::ALL {
        assert!(
            root.find("g")
                .iter()
                .any(|g| g.attr("data-arch") == Some(arch.key()))
        );
    }

    let single = SpatialTopology {
        title: "Isolated Island".into(),
        note: "Single region with zero channels.".into(),
        provenance: ProvenanceTag::UncalibratedAnalytical,
        regions: vec![SpatialRegionNode {
            id: "solo".into(),
            name: "Solo".into(),
            arch: SpatialArch::Pisa,
            clock_ps: 1000,
            local_words: 0,
        }],
        channels: vec![],
    };
    let solo_root = assert_svg_root(
        &render_spatial_topo_svg(&single).unwrap(),
        "spatial-topology",
        "[I] UNCALIBRATED",
    );
    assert!(
        solo_root
            .find("text")
            .iter()
            .any(|t| t.text.contains("No directed SPSC channels"))
    );

    let non_zero_tl = SpatialTimeline {
        title: "Residual Diagnostic".into(),
        note: "Non-zero residual state triggers warning badge.".into(),
        provenance: ProvenanceTag::CalibratedSim,
        regions: vec![
            TimelineRegion {
                id: "a".into(),
                name: "A".into(),
                arch: SpatialArch::Pisa,
            },
            TimelineRegion {
                id: "b".into(),
                name: "B".into(),
                arch: SpatialArch::Native,
            },
        ],
        channels: vec![TimelineChannel {
            id: "ab".into(),
            name: "AB".into(),
            src: "a".into(),
            dst: "b".into(),
            capacity: 2,
            link: SpatialLink::SyncWire,
        }],
        steps: vec![TimelineStep {
            tick: 0,
            time_ps: 0.0,
            direction: FlowDirection::Forward,
            region_events: vec![RegionStepEvent {
                region_id: "a".into(),
                op: RegionOp::Send,
                channel_id: Some("ab".into()),
            }],
            channel_occupancies: vec![ChannelOccupancy {
                channel_id: "ab".into(),
                occupancy: 1,
                stalled: false,
            }],
        }],
        conservation: ConservationCheck {
            forward_tokens: 1,
            reverse_tokens: 0,
            committed_tokens: 0,
            residual_words: 1,
            residual_pj: 0.25,
            bit_conserved: false,
        },
    };
    let diag_root = assert_svg_root(
        &render_spatial_timeline_svg(&non_zero_tl).unwrap(),
        "spatial-timeline",
        "[S] CALIBRATED",
    );
    assert!(
        diag_root
            .find("g")
            .iter()
            .any(|g| g.attr("data-zero-residual") == Some("false"))
    );
    assert!(
        diag_root
            .find("text")
            .iter()
            .any(|t| t.text.contains("RESIDUAL 1 words"))
    );
}
