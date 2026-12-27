#![doc = "Checked bursts through all ordered pairs of electrical and optical ports."]

use super::*;
use crate::spatial_map::render::{comparison_json, comparison_markdown};
use recant_mir::spatial::{LinkKind, SpatialError};

fn graph() -> Graph {
    let mut g = Graph::new(Mapping::default());
    let input = g.region(Stage::Input, "Input").unwrap();
    let a = g.region(Stage::Convolution, "Conv").unwrap();
    let b = g.region(Stage::Qkv, "Projection").unwrap();
    let watcher = g.region(Stage::Watcher, "Watcher").unwrap();
    let output = g.region(Stage::Output, "Output").unwrap();
    g.stream("x", input, a, 8, 2);
    g.stream("y", a, b, 8, 3);
    g.stream("z", b, watcher, 8, 4);
    g.stream("class_id", watcher, output, 8, 1);
    g
}

fn plan() -> SpatialAiPlan {
    let work = Work {
        parameters: 10,
        steps: 100,
        words: 4,
        duty: 0.75,
        compute_fj: 2000,
        compute_ps: 9700,
        ..Work::default()
    };
    graph().finish("sample".into(), work).unwrap()
}

#[test]
fn every_gate_and_controller_refuses_optical() {
    let mapping = Mapping {
        electrical: Arch::OpticalMzi,
        ..Mapping::default()
    };
    for stage in [
        Stage::Input,
        Stage::ResidualRelu,
        Stage::Watcher,
        Stage::Attention,
        Stage::Normalize,
        Stage::ReversibleFfn,
        Stage::WeightController,
        Stage::Output,
    ] {
        assert!(stage.placement(mapping).is_err(), "{stage:?}");
    }
    for stage in [Stage::Convolution, Stage::Qkv] {
        for linear in [Arch::TwoLal, Arch::S2Lal, Arch::OpticalMzi] {
            assert_eq!(stage.placement(Mapping { linear, ..mapping }), Ok(linear));
        }
        assert!(
            stage
                .placement(Mapping {
                    linear: Arch::Rtwo,
                    ..mapping
                })
                .is_err()
        );
    }
}

#[test]
fn rejects_self_loop_and_zero_capacity() {
    for expected in [
        SpatialError::SelfLoop(ChannelId(0)),
        SpatialError::ZeroCapacity(ChannelId(0)),
    ] {
        let mut g = graph();
        let ch = &mut g.program.topology.channels[0];
        if matches!(expected, SpatialError::SelfLoop(_)) {
            ch.dst = ch.src;
        } else {
            ch.capacity = 0;
        }
        assert_eq!(check(&g.program, &g.stages), Err(expected.to_string()));
    }
}

#[test]
fn refuses_wrong_producer_and_consumer() {
    for producer in [true, false] {
        let mut g = graph();
        let ch = &mut g.program.topology.channels[0];
        let wrong = if producer {
            ch.src = RegionId(2);
            SpatialError::WrongProducer(RegionId(0), ch.id)
        } else {
            ch.dst = RegionId(2);
            SpatialError::WrongConsumer(RegionId(1), ch.id)
        };
        assert_eq!(check(&g.program, &g.stages), Err(wrong.to_string()));
    }
}

#[test]
fn refuses_slack_empty_and_uncommitted_regions() {
    let mut g = graph();
    g.program.topology.channels[0].capacity += 1;
    assert!(check(&g.program, &g.stages).is_err());
    let mut g = graph();
    g.region(Stage::Input, "Unused").unwrap();
    assert!(check(&g.program, &g.stages).is_err());
    let mut g = graph();
    let output = g.program.regions.last_mut().unwrap();
    output.ops[0] = ChannelOp::Recv {
        channel: ChannelId(3),
        reg: 0,
    };
    g.program.topology.regions.last_mut().unwrap().local_words = 1;
    wf::check(&g.program).unwrap();
    assert!(check(&g.program, &g.stages).is_err());
}

#[test]
fn refuses_premature_commit_even_with_permission() {
    let mut g = graph();
    g.program.regions[1].allows_horizon = true;
    g.program.regions[1].ops[0] = ChannelOp::Commit {
        channel: ChannelId(0),
    };
    wf::check(&g.program).unwrap();
    assert!(check(&g.program, &g.stages).is_err());
}

#[test]
fn same_domain_detours_pay_two_adapters_per_word() {
    let r = plan().roofline().unwrap();
    for row in &r.links {
        let wdm = row.link == LinkKind::OpticalWdm;
        assert_eq!(row.adapter_count, if wdm { 2 } else { 6 });
        assert_eq!(row.adapter_pj, if wdm { 1.6 } else { 4.8 });
        assert_eq!(row.boundaries, 2);
        assert_eq!(row.eoe_count, 6);
        assert_eq!(row.eoe_pj, 4.8);
    }
    assert_eq!(r.links[1].link_pj, 10.0);
    assert_eq!(r.links[3].link_pj, 8.4);
    assert_eq!(r.optimal_link(), LinkKind::OpticalWdm);
}

#[test]
fn prices_all_fabrics_and_breaks_ties_in_canonical_order() {
    let mut r = plan().roofline().unwrap();
    assert_eq!(r.links.each_ref().map(|p| p.link), LinkKind::ALL);
    assert_eq!(
        r.links.each_ref().map(|p| p.transfer_pj),
        [0.8, 0.4, 50.0, 2.0]
    );
    assert_eq!(
        r.links.each_ref().map(|p| p.link_ps),
        [930, 890, 1740, 1250]
    );
    for row in &mut r.links {
        assert_eq!(row.bits, 80);
        assert_eq!(row.throughput_per_s, 1e12 / (9700 + row.link_ps) as f64);
        row.total_pj = 1.0;
    }
    assert_eq!(r.optimal_link(), LinkKind::SyncWire);
}

#[test]
fn measured_duty_prices_both_weight_states_once() {
    let r = plan().roofline().unwrap();
    assert_eq!(r.retention_pj, (100.0 + 300.0 / 8.0) / 1000.0);
    for p in r.links {
        assert!((p.total_pj - (2.1375 + p.link_pj)).abs() < 1e-12);
        assert_eq!(p.link_fraction, p.link_pj / p.total_pj);
    }
}

#[test]
fn surface_only_commits_the_class_channel() {
    let p = plan();
    let s = p.source();
    assert_eq!(s, p.source());
    assert!(s.starts_with("edition \"2028\"\n"));
    assert_eq!(s.matches("commit ").count(), 1);
    assert!(s.contains("commit class_id;"));
    assert_eq!(s.matches("send ").count(), 4);
    assert_eq!(s.matches("recv ").count(), 3);
    assert!(s.contains("channel y: Stream<u8, 3> from Conv to Projection via wdm"));
}

#[test]
fn disclosures_are_present_even_for_empty_reports() {
    for reports in [vec![], vec![plan().roofline().unwrap()]] {
        for text in [comparison_markdown(&reports), comparison_json(&reports)] {
            assert!(text.contains("[I] UNCALIBRATED"));
        }
    }
}

#[test]
fn json_and_markdown_escape_text_and_canonicalize_numbers() {
    let mut r = plan().roofline().unwrap();
    r.name = "a\\|b`&<b>[x](y)Ω\"\n\r\t\x08\x00\x1f\x7f".into();
    r.park_duty_cycle_frac = -0.0;
    r.compute_pj = f64::NAN;
    r.links[0].total_pj = f64::INFINITY;
    r.links[1].eoe_pj = f64::NEG_INFINITY;
    r.links[2].adapter_pj = -0.0;
    let rows = [r];
    let json = comparison_json(&rows);
    let md = comparison_markdown(&rows);
    assert_eq!(json, comparison_json(&rows));
    assert_eq!(md, comparison_markdown(&rows));
    assert!(json.contains(r#"a\\|b`&<b>[x](y)Ω\"\n\r\t\b\u0000\u001f"#));
    assert!(md.contains(r#"a\\\|b\`&amp;&lt;b&gt;\[x\](y)Ω"\n\r\u0009\u0008\u0000\u001f\u007f"#));
    assert_eq!(json.matches(":null").count(), 3);
    for text in [&md, &json] {
        assert!(!text.contains("-0"));
        assert!(!text.contains("NaN"));
        assert!(!text.chars().any(|c| c < ' ' && c != '\n'));
    }
}
