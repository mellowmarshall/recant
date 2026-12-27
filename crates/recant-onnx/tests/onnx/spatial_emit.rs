//! Live Edition 2028 checks from serialized quantized ONNX graphs.

use crate::baby_jev::baby_jev_spec;
use crate::transformer_fixture::{INPUT, stack};
use recant_mir::interp;
use recant_mir::ir::Dir;
use recant_mir::spatial::LinkKind;
use recant_onnx::parse_tcn::parse_tcn_onnx;
use recant_onnx::spatial_emit::report::{Case, json, markdown};
use recant_onnx::spatial_emit::{Backward, Config, Program, emit_tcn, emit_transformer};
use recant_onnx::spatial_map::{Arch, Mapping};
use recant_onnx::tcn::{TcnHeadRequant, TcnRequant, eval_tcn_reference};
use recant_onnx::tcn_proto::encode_tcn_onnx;
use recant_onnx::{proto, rev_transformer, tensor::INT8};
use recant_syntax::spatial::{self, Architecture, Link, Operation, ScalarType};

const WINDOW: [i32; 16] = [
    40, -60, 90, -110, 120, -25, 75, -95, -30, 55, 20, -80, -40, 115, 75, 10,
];

fn matrix(link: LinkKind) {
    let fixture = baby_jev_spec();
    let tcn = parse_tcn_onnx(
        &encode_tcn_onnx(&fixture).unwrap(),
        fixture.name,
        fixture.class_labels,
    )
    .unwrap();
    let model = proto::model(&crate::transformer::stack(1, INT8)).unwrap();
    let net = rev_transformer::parse(&model).unwrap();
    let mapping = Mapping {
        link,
        ..Mapping::default()
    };
    for capacity in [1, 2, 4] {
        for commit in [false, true] {
            let cfg = Config {
                mapping,
                capacity,
                commit,
            };
            let classifier = emit_tcn(&tcn, cfg).unwrap();
            let transformer = emit_transformer(&net, cfg).unwrap();
            for p in [&classifier, &transformer] {
                let s = p.source();
                assert!(s.starts_with("edition \"2028\"\n"));
                assert_eq!(s.matches("commit ").count(), usize::from(commit));
                let expected = format!("Stream<u32, {capacity}>");
                for line in s.lines().filter(|line| line.starts_with("channel ")) {
                    assert!(line.contains(&expected));
                    assert!(line.ends_with(&format!(" via {}", link.name())));
                }
            }
            for x in [INPUT, WINDOW, [-128; 16]] {
                let cls = classifier.verify(&x).unwrap();
                let pair = transformer.verify(&x).unwrap();
                let reference = eval_tcn_reference(&tcn, &x.map(|v| v as i8)).unwrap();
                assert_eq!(cls.output, [reference.predicted_class as i32]);
                assert_eq!(pair.output, rev_transformer::forward(&net, &x));
                for run in [cls, pair] {
                    assert!(run.forward_steps > 0 && run.backward_steps > 0);
                    if commit {
                        assert_eq!(run.backward, Backward::Horizon);
                        assert!(run.backward_steps < run.forward_steps);
                    } else {
                        assert_eq!(run.backward, Backward::Restored);
                        assert_eq!(run.forward_steps, run.backward_steps);
                    }
                }
            }
        }
    }
}

#[test]
fn wire() {
    matrix(LinkKind::SyncWire);
}

#[test]
fn hybrid_bond() {
    matrix(LinkKind::HybridBond);
}

#[test]
fn serdes() {
    matrix(LinkKind::SerDes);
}

#[test]
fn wdm() {
    matrix(LinkKind::OpticalWdm);
}

fn store(p: &Program<'_>, input: &[i32]) -> Vec<u32> {
    let mut start = vec![0; p.module().vars.len() + p.memory_words()];
    for (i, &x) in p.input().zip(input) {
        start[i] = x as u32;
    }
    start
}

#[test]
fn reconstruct_two_blocks_from_only_the_output_words() {
    let net = stack(2, 2);
    let p = emit_transformer(&net, Config::default()).unwrap();
    let ast = recant_syntax::parse_checked(p.source()).unwrap();
    let module = recant_mir::lower::lower(&ast).unwrap();
    assert_eq!(p.module(), &module);
    let checked = recant_mir::wf::check(&module).unwrap();
    for x in [INPUT, WINDOW, [127; 16]] {
        let initial = store(&p, &x);
        let mut only_output = vec![0; initial.len()];
        let y = rev_transformer::forward(&net, &x);
        assert_eq!(rev_transformer::inverse(&net, &y), x);
        for (i, v) in p.output().zip(y) {
            only_output[i] = v as u32;
        }
        assert_eq!(
            interp::run(&checked, Dir::Forward, 256, 256, &initial).unwrap(),
            only_output
        );
        assert_eq!(
            interp::run(&checked, Dir::Backward, 256, 256, &only_output).unwrap(),
            initial
        );
    }
}

#[test]
fn causal_features_pool_and_logits_before_uncomputation() {
    for exact in [false, true] {
        let mut spec = baby_jev_spec();
        if exact {
            spec.layers[0].requant = TcnRequant::Shift {
                input_zero: -4,
                weight_zero: 1,
                output_zero: 2,
                shift: 1,
            };
            spec.head.requant = TcnHeadRequant::Exact {
                input_zero: 0,
                weight_zero: -2,
            };
            spec.head.biases = vec![i32::MIN + 10000, -20000, -20000, -30000, -40000];
            spec.head.weights.fill(-2);
        }
        let p = emit_tcn(
            &spec,
            Config {
                capacity: 3,
                ..Config::default()
            },
        )
        .unwrap();
        let mut m = p.module().clone();
        m.main = m
            .procs
            .iter()
            .find(|f| f.name == "compute_logits")
            .unwrap()
            .clone();
        let c = recant_mir::wf::check(&m).unwrap();
        for x in [WINDOW, INPUT, [127; 16], [-128; 16]] {
            let reference = eval_tcn_reference(&spec, &x.map(|v| v as i8)).unwrap();
            let initial = store(&p, &x);
            let result = interp::run(&c, Dir::Forward, 256, 256, &initial).unwrap();
            let tensor = |prefix: &str, values: &[i32]| {
                for (i, &v) in values.iter().enumerate() {
                    let key = format!("{prefix}{i}");
                    let at = m.vars.iter().position(|name| *name == key).unwrap();
                    assert_eq!(result[at] as i32, v, "{key}");
                }
            };
            tensor("Conv0_1::x", &reference.layer_outputs[0]);
            tensor("Conv0_2::x", &reference.layer_outputs[1]);
            tensor("EnumWatcher::feature", &reference.layer_outputs[2]);
            tensor("EnumWatcher::pooled", &reference.pooled);
            tensor("EnumWatcher::logit", &reference.logits);
            assert_eq!(
                interp::run(&c, Dir::Backward, 256, 256, &result).unwrap(),
                initial
            );
            let run = p.verify(&x).unwrap();
            if exact {
                assert_eq!(run.output, [1]);
            }
        }
    }
}

#[test]
fn changed_affine_and_attention_parameters_and_short_final_burst() {
    let mut net = stack(1, 4);
    let b = &mut net.blocks[0];
    b.norm1.gain[1] = -1.5;
    b.norm2.bias[0] = -0.5;
    b.norm2.epsilon = 0.1;
    b.attention.qkv[1].bias[0] = -4;
    b.attention.attn.scale.shift = 0;
    b.attention.attn.scale.mul = 2;
    b.ffn[0].w[0] = -5;
    let cfg = Config {
        capacity: 3,
        mapping: Mapping {
            linear: Arch::TwoLal,
            electrical: Arch::Rtwo,
            link: LinkKind::HybridBond,
        },
        ..Config::default()
    };
    let p = emit_transformer(&net, cfg).unwrap();
    let graph = spatial::parse(p.source()).unwrap();
    assert_eq!(graph.regions.len(), 7);
    assert_eq!(graph.channels.len(), 9);
    for r in &graph.regions {
        assert_eq!(
            r.arch,
            if r.name == "Qkv0" {
                Architecture::TwoLal
            } else {
                Architecture::Rtwo
            }
        );
    }
    for ch in &graph.channels {
        assert_eq!(
            (ch.element, ch.capacity, ch.link),
            (ScalarType::U32, 3, Link::HybridBond)
        );
        assert_eq!(ch.sites.len(), 2);
        assert!(ch.sites.iter().any(|s| s.operation == Operation::Send));
        assert!(ch.sites.iter().any(|s| s.operation == Operation::Recv));
    }
    let run = p.verify(&INPUT).unwrap();
    assert_ne!(run.output, rev_transformer::forward(&stack(1, 4), &INPUT));
    assert_eq!(run.transfers, [16, 2, 16, 48, 2, 16, 48, 2, 16]);
}

#[test]
fn refuses_invalid_models_configuration_and_inputs() {
    let mut spec = baby_jev_spec();
    let mut net = stack(1, 2);
    for capacity in [0, usize::MAX] {
        let cfg = Config {
            capacity,
            ..Config::default()
        };
        assert!(emit_tcn(&spec, cfg).is_err());
        assert!(emit_transformer(&net, cfg).is_err());
    }
    for (linear, electrical) in [(Arch::Rtwo, Arch::S2Lal), (Arch::S2Lal, Arch::OpticalMzi)] {
        let cfg = Config {
            mapping: Mapping {
                linear,
                electrical,
                ..Mapping::default()
            },
            ..Config::default()
        };
        assert!(emit_tcn(&spec, cfg).is_err());
        assert!(emit_transformer(&net, cfg).is_err());
    }
    assert!(LinkKind::parse("unknown").is_none());
    let p = emit_tcn(&spec, Config::default()).unwrap();
    for input in [&INPUT[..15], &[128; 16], &[-129; 16]] {
        assert!(p.verify(input).is_err());
    }
    spec.layers[0].pad_right = 1;
    net.blocks[0].attention.num_heads = 3;
    assert!(emit_tcn(&spec, Config::default()).is_err());
    assert!(emit_transformer(&net, Config::default()).is_err());
    spec.layers.clear();
    net.blocks.clear();
    assert!(emit_tcn(&spec, Config::default()).is_err());
    assert!(emit_transformer(&net, Config::default()).is_err());
}

#[test]
fn emitted_source_enforces_law_l13() {
    let net = stack(1, 2);
    let p = emit_transformer(
        &net,
        Config {
            commit: true,
            ..Config::default()
        },
    )
    .unwrap();
    let source = p.source();
    let graph = spatial::parse(source).unwrap();
    assert_eq!(
        graph
            .channels
            .last()
            .unwrap()
            .sites
            .iter()
            .filter(|s| s.operation == Operation::Commit)
            .count(),
        1
    );
    for (old, new, code) in [
        ("edition \"2028\"", "", "R-SPT-001"),
        (
            "from Input to Normalize0",
            "from Unknown to Normalize0",
            "R-SPT-002",
        ),
        ("via wdm", "via invalid", "R-SPT-003"),
        ("at optical", "at invalid", "R-SPT-003"),
        ("Stream<u32, 2>", "Stream<u32, 0>", "R-SPT-003"),
        (
            "from Input to Normalize0",
            "from Normalize0 to Input",
            "R-SPT-004",
        ),
        (
            "send streams0, payload",
            "Normalize0::x0 += 1; send streams0, payload",
            "R-SPT-005",
        ),
        (
            "send streams0, payload",
            "send streams0, payload; send streams0, payload",
            "R-SPT-006",
        ),
        ("Stream<u32, 2>", "Stream<u32, 1>", "R-SPT-007"),
        ("needs(Horizon)", "", "R-SPT-008"),
    ] {
        let edited = source.replacen(old, new, 1);
        assert_ne!(edited, source);
        let errors = recant_syntax::parse_checked(&edited).unwrap_err();
        assert_eq!(errors[0].code.id(), code, "{old}: {:?}", errors[0]);
    }
}

#[test]
fn reports_escape_display_names_and_preserve_live_counts() {
    let mut spec = baby_jev_spec();
    spec.name = "Baby | \"Jev\"\n\\\t\u{0001}".into();
    let p = emit_tcn(&spec, Config::default()).unwrap();
    assert!(!p.source().contains("Baby"));
    assert_eq!(
        p.source(),
        emit_tcn(&spec, Config::default()).unwrap().source()
    );
    assert!(Case::run(&p, "empty", &[]).is_err());
    let cases = [Case::run(&p, "model.rc", &[WINDOW.to_vec(), INPUT.to_vec()]).unwrap()];
    let j = json(&cases);
    let md = markdown(&cases);
    assert!(j.contains(r#"Baby | \"Jev\"\n\\\t\u0001"#));
    assert!(j.contains(r#""forward_matches":2,"restored":2,"horizon_refusals":0"#));
    assert!(j.contains(r#""transfers":553"#));
    assert!(j.contains(r#""fifo_sram_bytes":112"#));
    assert!(md.contains(r"Baby \|"));
    for report in [j, md] {
        assert!(report.contains("[I] UNCALIBRATED"));
    }
}

#[test]
fn pisa_t_full_store_matches_rmir_in_both_directions() {
    use recant_backend::exec::Outcome;
    use recant_emu::machine::Dir;
    let net = stack(1, 2);
    let spec = baby_jev_spec();
    for p in [
        emit_tcn(&spec, Config::default()).unwrap(),
        emit_transformer(&net, Config::default()).unwrap(),
    ] {
        let m = p.module();
        let checked = recant_mir::wf::check(m).unwrap();
        let code = recant_backend::compile_mem(&checked, p.memory_words() as u32).unwrap();
        let run = |s: &[u32], dir| match code.run_seen(code.load(s, dir), 50_000_000, |_| {}) {
            Outcome::Done(words) => words,
            other => panic!("emulator stopped: {other:?}"),
        };
        let start = store(&p, &INPUT);
        let expected =
            recant_mir::interp::run(&checked, recant_mir::ir::Dir::Forward, 1024, 1024, &start)
                .unwrap();
        let end = run(&start, Dir::Forward);
        assert_eq!(end, expected);
        assert_eq!(run(&end, Dir::Backward), start);
    }
}

#[test]
fn partition_serialized_transformer() {
    use recant_onnx::spatial_partition::{Network, Policy};
    let model = proto::model(&crate::transformer::stack(2, INT8)).unwrap();
    let net = rev_transformer::parse(&model).unwrap();
    let network = Network::transformer(&net, &INPUT).unwrap();
    let p = network.emit(6, Policy::default()).unwrap();
    for x in [INPUT, WINDOW] {
        let y = p.verify(&x).unwrap().output;
        assert_eq!(y, rev_transformer::forward(&net, &x));
        assert_eq!(rev_transformer::inverse(&net, &y), x);
    }
}
