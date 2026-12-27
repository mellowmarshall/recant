#![doc = "Spatial plans against the parked models and the MIR Kahn scheduler."]

use crate::baby_jev::{baby_jev_spec, watcher};
use crate::transformer_fixture as fixture;
use recant_mir::spatial::{self, ChannelOp, LinkKind, SchedulePolicy, SpatialState, wf};
use recant_mir::target::TargetArch;
use recant_onnx::spatial_map::{Arch, Mapping, SpatialAiPlan, Stage};
use recant_onnx::tcn_parked::ParkedWeightConfig::{PerWeight, SharedValues};
use recant_onnx::tcn_roofline::TcnRoofline;
use recant_onnx::transformer_parked::{
    TransformerParkPolicy::{PerLayer, SharedBank},
    lower_transformer_parked,
};

fn verify(p: &SpatialAiPlan, output: &str, width: usize) {
    let program = p.program();
    wf::check_topology(&program.topology).unwrap();
    wf::check(program).unwrap();
    let topology = &program.topology;
    let last = topology.channels.last().unwrap();
    assert_eq!(last.name, output);
    assert_eq!(last.capacity, width);
    assert_eq!(p.stages().last(), Some(&Stage::Output));
    assert!(program.invert().is_err());
    let mut initial = SpatialState::zeroed(topology).unwrap();
    for body in &program.regions {
        assert!(!body.ops.is_empty());
        assert_eq!(body.allows_horizon, body.region == last.dst);
        for op in &body.ops {
            match *op {
                ChannelOp::Send { reg, channel } => {
                    initial.registers.get_mut(&body.region).unwrap()[reg] = (reg % 255 + 1) as u32;
                    assert_eq!(topology.channels[channel.0 as usize].src, body.region);
                }
                ChannelOp::Recv { channel, .. } => {
                    assert_ne!(channel, last.id);
                    assert_eq!(topology.channels[channel.0 as usize].dst, body.region);
                }
                ChannelOp::Commit { channel } => assert_eq!(channel, last.id),
                _ => panic!("unexpected port operation"),
            }
        }
    }
    let run = spatial::verify_schedule_invariance(program, &initial).unwrap();
    assert_eq!(run.committed.len(), 1);
    assert_eq!(run.committed[&last.id].len(), width);
    for ch in &topology.channels {
        assert_ne!(ch.src, ch.dst);
        assert!(ch.capacity > 0);
        assert_eq!(run.transfers[&ch.id].len(), ch.capacity);
        assert!(run.transfers[&ch.id].iter().all(|&word| word != 0));
        assert!(run.state.channels[&ch.id].is_empty());
    }
    let mut reversible = program.clone();
    reversible.topology.channels.pop();
    reversible.topology.regions.pop();
    reversible.regions.pop();
    for body in &mut reversible.regions {
        body.ops
            .retain(|op| !matches!(op, ChannelOp::Send { channel, .. } if *channel == last.id));
    }
    initial.registers.remove(&last.dst);
    initial.channels.remove(&last.id);
    let forward = spatial::verify_schedule_invariance(&reversible, &initial).unwrap();
    assert!(forward.committed.is_empty());
    let back =
        spatial::exec_backward(&reversible, &forward.state, SchedulePolicy::ClockDriven).unwrap();
    assert_eq!(back.state, initial);
    let src = p.source();
    assert_eq!(src, p.source());
    assert_eq!(src.matches("commit ").count(), 1);
    assert!(src.contains(&format!("commit {output};")));
    assert!(!src.contains("burn"));
    assert_eq!(src.matches("channel ").count(), topology.channels.len());
    for (r, role) in topology.regions.iter().zip(p.stages()) {
        assert_eq!(
            r.arch == TargetArch::OpticalMzi,
            matches!(role, Stage::Convolution | Stage::Qkv)
        );
    }
}

#[test]
fn dilated_taps_storage_and_wire_volume_match_the_parked_program() {
    let spec = baby_jev_spec();
    for (config, words) in [(SharedValues, 8), (PerWeight, 108)] {
        let p = SpatialAiPlan::for_tcn(&spec, config, Mapping::default()).unwrap();
        verify(&p, "class_id", 1);
        let r = p.roofline().unwrap();
        let reference = TcnRoofline::for_tcn(&spec, &config).unwrap();
        assert_eq!((r.parameter_count, r.parked_weight_words), (125, words));
        assert_eq!(
            r.park_duty_cycle_frac,
            reference.lifecycle.park_duty_cycle_frac
        );
        assert_eq!(
            r.linear_updates,
            4 * (spec.validate().unwrap().macs_per_step - spec.head.weights.len()) as u64
        );
        assert_eq!(r.optimal_link(), LinkKind::HybridBond);
        assert_eq!(r.links[1].bits, 4616);
        assert_eq!(r.links[1].boundaries, 9);
        assert_eq!(r.links[1].eoe_count, 179);
        assert_eq!(r.links[1].eoe_pj, 380.8);
        assert_eq!(r.links[1].link_pj, 403.88);
        assert_eq!(r.links[3].adapter_pj, 161.6);
        if config == SharedValues {
            assert_eq!(r.compute_pj, 601.473);
            assert_eq!(r.retention_pj, 29.429);
        }
    }
}

#[test]
fn watcher_shares_the_bank_and_has_only_one_enum_horizon() {
    let w = watcher();
    let p = SpatialAiPlan::for_watcher(&w, SharedValues, Mapping::default()).unwrap();
    verify(&p, "class_id", 1);
    let r = p.roofline().unwrap();
    let reference = TcnRoofline::for_watcher(&w, &SharedValues).unwrap();
    assert_eq!(
        r.park_duty_cycle_frac,
        reference.lifecycle.park_duty_cycle_frac
    );
    assert_eq!((r.parameter_count, r.parked_weight_words), (250, 8));
    assert_eq!(r.linear_updates, 4672);
    assert_eq!(
        p.stages()
            .iter()
            .filter(|&&s| s == Stage::Convolution)
            .count(),
        6
    );
    assert_eq!(
        p.stages().iter().filter(|&&s| s == Stage::Watcher).count(),
        1
    );
}

#[test]
fn reversible_stack_reports_actual_weight_word_steps_for_every_shape() {
    for (layers, heads, policy, words) in [
        (1, 2, SharedBank, 12),
        (2, 2, PerLayer, 96),
        (1, 4, SharedBank, 12),
    ] {
        let net = fixture::stack(layers, heads);
        let p = SpatialAiPlan::for_transformer(&net, policy, &fixture::INPUT, Mapping::default())
            .unwrap();
        verify(&p, "tokens", 16);
        let r = p.roofline().unwrap();
        let w = lower_transformer_parked(&net, policy, &fixture::INPUT)
            .unwrap()
            .report
            .lifecycle;
        assert_eq!(
            (r.parameter_count, r.parked_weight_words),
            (127 * layers, words)
        );
        assert_eq!(r.park_duty_cycle_frac, w.park_duty_cycle_frac);
        assert_eq!(r.forward_steps, w.forward_steps);
        let active = w.forward_steps * words as u64 - w.parked_word_steps;
        assert_eq!(
            r.retention_pj,
            (8 * active + w.parked_word_steps) as f64 / 8000.0
        );
        assert_eq!(r.linear_updates, 144 * layers as u64);
        assert_eq!(r.links[1].eoe_count, 33 * layers as u64);
        assert_eq!(r.links[1].eoe_pj, 86.4 * layers as f64);
        assert_eq!(
            p.stages()
                .iter()
                .filter(|&&s| s == Stage::Attention)
                .count(),
            layers
        );
    }
}

#[test]
fn electrical_placement_reprices_the_same_convolution_taps() {
    let mut spec = baby_jev_spec();
    spec.name = "poor label\nregion Bogus at optical {".into();
    let cfg = Mapping {
        electrical: Arch::Rtwo,
        linear: Arch::TwoLal,
        link: LinkKind::SerDes,
    };
    let p = SpatialAiPlan::for_tcn(&spec, SharedValues, cfg).unwrap();
    assert!(p.source().contains("region Conv0_0 at 2lal"));
    assert!(p.source().contains("region EnumWatcher at rtwo"));
    assert!(p.source().contains("via serdes"));
    assert!(!p.source().contains("Bogus"));
    let r = p.roofline().unwrap();
    assert_eq!(r.compute_pj, 568.769);
    for row in r.links {
        assert_eq!((row.boundaries, row.eoe_count, row.eoe_pj), (0, 0, 0.0));
        assert_eq!(
            row.adapter_pj,
            if row.link == LinkKind::OpticalWdm {
                923.2
            } else {
                0.0
            }
        );
    }
}

#[test]
fn rejects_malformed_geometry_placement_and_sample() {
    let mut spec = baby_jev_spec();
    let cfg = Mapping {
        electrical: Arch::OpticalMzi,
        ..Mapping::default()
    };
    assert!(SpatialAiPlan::for_tcn(&spec, SharedValues, cfg).is_err());
    spec.layers[0].dilation = 0;
    assert!(SpatialAiPlan::for_tcn(&spec, SharedValues, Mapping::default()).is_err());
    let mut w = watcher();
    w.classifiers.clear();
    assert!(SpatialAiPlan::for_watcher(&w, SharedValues, Mapping::default()).is_err());
    let mut net = fixture::stack(1, 2);
    assert!(SpatialAiPlan::for_transformer(&net, SharedBank, &[], Mapping::default()).is_err());
    net.blocks[0].attention.num_heads = 0;
    assert!(
        SpatialAiPlan::for_transformer(&net, SharedBank, &fixture::INPUT, Mapping::default())
            .is_err()
    );
}
