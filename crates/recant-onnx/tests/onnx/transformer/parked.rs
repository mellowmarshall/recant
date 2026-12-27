//! Independent replay of the generated source, including per-slot park intervals.

use recant_mir::charge_audit::{ChargeClassification, audit};
use recant_mir::interp::{self, Cell, Ran, Site, State};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp};
use recant_mir::{park, wf};
use recant_onnx::attention::{self, MultiHeadAttention};
use recant_onnx::rev_transformer::{self, RevTransformer};
use recant_onnx::transformer_parked::{
    ParkedTransformerProgram, TransformerParkPolicy, lower_multi_head_parked,
    lower_transformer_parked,
};
use recant_onnx::{proto, tensor::INT8};
use std::collections::BTreeMap;

pub(super) use crate::transformer_fixture::INPUT;

#[test]
fn spatial_sample_stack_matches_parsed_onnx() {
    assert_eq!(crate::transformer_fixture::stack(2, 2), stack(2));
}

pub(super) const POLICIES: [TransformerParkPolicy; 2] = [
    TransformerParkPolicy::SharedBank,
    TransformerParkPolicy::PerLayer,
];

pub(super) fn stack(layers: usize) -> RevTransformer {
    rev_transformer::parse(&proto::model(&super::stack(layers, INT8)).unwrap()).unwrap()
}

pub(super) fn set_heads(layer: &mut MultiHeadAttention, heads: usize) {
    layer.num_heads = heads;
    layer.attn.d_k = layer.wo.k / heads;
    layer.attn.d_v = layer.attn.d_k;
}

fn check(program: &ParkedTransformerProgram, input: &[i32], output: &[i32]) {
    let layout = &program.layout;
    let source = &program.source;
    let declarations = source.split_once("procedure ").unwrap().0;
    assert!(
        declarations
            .lines()
            .all(|line| line.split_whitespace().count() <= 16)
    );
    assert_eq!(
        declarations.split_whitespace().collect::<Vec<_>>(),
        layout.vars
    );
    let ast = recant_syntax::parse_checked(source).unwrap();
    let (module, map) = recant_mir::lower::lower_mapped(&ast).unwrap();
    assert_eq!(module, program.module);
    let checked = wf::check(&module).unwrap();
    assert!(park::diagnostics(&checked, &map).is_empty());
    let report = audit(&module);
    assert_eq!(report.classification, ChargeClassification::ZeroBurn);
    assert!(report.involution.holds && report.park_valid && report.involution.inverse_park_valid);
    assert_eq!(report.burn_sites().count(), 0);
    let w = &program.report.lifecycle;
    assert_eq!(w.classification, report.classification);
    assert!(w.involutive && w.park_sound && w.forward_parity_verified);
    assert!(w.scratch_zero_verified && w.backward_restoration_verified);
    assert_eq!(w.burn_sites, 0);
    let mut expected = layout.store(input, &program.rom);
    let start = State::flat(module.vars.len(), &expected).unwrap();
    for (cell, &v) in expected[layout.output.clone()].iter_mut().zip(output) {
        *cell = v as u32;
    }
    let sites: BTreeMap<_, _> = report
        .sites
        .iter()
        .map(|s| ((s.proc_index, Site::Instr(s.block, s.instr_index)), s))
        .collect();
    let mut intervals = BTreeMap::new();
    let (mut steps, mut word_steps, mut parks, mut wakes) = (0, 0, 0, 0);
    let end = interp::run_seen(&checked, Dir::Forward, 16, 0, start.clone(), |step| {
        steps += 1;
        let Ran::Instr(Oriented::Flag { op, .. }) = step.ran else {
            return;
        };
        let site = sites[&(step.proc, step.site)];
        let slot = site.slot.unwrap();
        if slot < layout.scratch.end {
            assert!(matches!(
                op,
                FlagOp::Park { z: true } | FlagOp::Wake { z: true }
            ));
            return;
        }
        match op {
            FlagOp::Park { z: false } => {
                assert!(intervals.insert(slot, steps).is_none());
                parks += 1;
            }
            FlagOp::Wake { z: false } => {
                if site.proc_name != "weight_load" {
                    assert_eq!(intervals.len(), w.parked_weight_words);
                    assert!(site.proc_name.contains("_mac_") || site.proc_name.ends_with("_load"));
                }
                word_steps += steps - intervals.remove(&slot).unwrap();
                wakes += 1;
            }
            _ => panic!("unexpected weight transition"),
        }
    })
    .unwrap();
    assert_eq!(w.forward_steps, steps);
    assert!(intervals.is_empty());
    assert_eq!((w.park_ops, w.wake_ops), (parks, wakes));
    assert_eq!(parks, wakes);
    assert_eq!(w.parked_word_steps, word_steps);
    assert_eq!(
        w.park_duty_cycle_frac,
        word_steps as f64 / (steps * w.parked_weight_words as u64) as f64
    );
    assert_eq!(end.words(), expected);
    assert!(end.vars.iter().all(|c| c.park.is_none()));
    let mut backward = 0;
    let back = interp::run_seen(&checked, Dir::Backward, 16, 0, end, |_| backward += 1).unwrap();
    assert_eq!(back, start);
    assert_eq!(w.backward_steps, backward);
}

#[test]
fn stack_replays_every_word_and_park_interval() {
    let mut net = stack(2);
    set_heads(&mut net.blocks[1].attention, 4);
    net.blocks[1].ffn[1].bias[0] = -7;
    net.blocks[1].attention.qkv[0].zw = 1;
    let y = rev_transformer::forward(&net, &INPUT);
    assert!(INPUT.iter().zip(&y).any(|(a, b)| (a - b).abs() > 128));
    assert_eq!(rev_transformer::inverse(&net, &y), INPUT);
    for policy in POLICIES {
        let p = lower_transformer_parked(&net, policy, &INPUT).unwrap();
        assert_eq!(p.report.policy, policy);
        assert_eq!(p.report.heads_per_layer, [2, 4]);
        assert_eq!(p.layout.input, p.layout.output);
        check(&p, &INPUT, &y);
        for tag in ["f0p0", "f0p1", "f0p2", "f0o", "g0up", "g0down", "g1down"] {
            let mac = p
                .source
                .split_once(&format!("procedure {tag}_mac_0_0\n"))
                .unwrap()
                .1;
            let mac = mac.split_once("\nprocedure").unwrap().0;
            assert!(mac.contains("wake wt") && mac.contains(" * wt") && mac.contains("park wt"));
            assert!(!mac.contains(" * t;"));
        }
    }
}

#[test]
fn dedicated_bank_holds_disjoint_layer_coefficients() {
    let p = lower_transformer_parked(&stack(2), TransformerParkPolicy::PerLayer, &INPUT).unwrap();
    let mut loader = p.module.clone();
    loader.main = loader
        .procs
        .iter()
        .find(|p| p.name == "weight_load")
        .unwrap()
        .clone();
    let start = p.layout.store(&INPUT, &p.rom);
    let state = State::flat(loader.vars.len(), &start).unwrap();
    let loaded =
        interp::run_state(&wf::check(&loader).unwrap(), Dir::Forward, 16, 0, state).unwrap();
    let bank = &loaded.vars[p.layout.scratch.end..];
    let expected: Vec<_> = p
        .rom
        .stages
        .iter()
        .flatten()
        .flat_map(|b| &p.rom.words[b.w as usize..b.b as usize])
        .filter(|&&w| w != 0)
        .map(|&w| Cell {
            w,
            park: Some(false),
        })
        .collect();
    assert_eq!(bank, expected);
    assert_eq!(bank.len(), 96);
    let audit = audit(&p.module);
    for site in audit.wake_sites().filter(|s| s.proc_name.contains("_mac_")) {
        let layer = (site.slot.unwrap() - p.layout.scratch.end) / 48;
        assert!(
            site.proc_name.starts_with(&format!("f{layer}"))
                || site.proc_name.starts_with(&format!("g{layer}"))
        );
    }
}

#[test]
fn standalone_attention_preserves_inputs_across_sequence_lengths() {
    let attention::AttnSpec::MultiHead(mut block) =
        attention::parse(&proto::model(&super::mha(false)).unwrap()).unwrap()
    else {
        panic!()
    };
    for (tokens, heads) in [(1, 1), (2, 2), (3, 4)] {
        set_heads(&mut block, heads);
        block.attn.seq_len = tokens;
        for l in block.qkv.iter_mut().chain([&mut block.wo]) {
            l.tokens = tokens;
        }
        let x = &INPUT[..tokens * 4];
        let y = attention::eval_multi_head(&block, x);
        assert_ne!(y, vec![0; x.len()]);
        for policy in POLICIES {
            let p = lower_multi_head_parked(&block, policy, x).unwrap();
            assert_ne!(p.layout.input, p.layout.output);
            assert_eq!(p.report.tokens, tokens);
            assert_eq!(p.report.parameter_count, 80);
            assert_eq!(p.report.total_weight_bits, 512);
            assert_eq!(p.report.normalization_bits, 0);
            assert_eq!(p.report.heads_per_layer, [heads]);
            check(&p, x, &y);
            println!("roofline {}", p.report.to_json());
        }
    }
}

#[test]
fn empty_adjusted_bank_emits_skip_and_zero_duty() {
    let mut block = stack(1).blocks.remove(0).attention;
    for l in block.qkv.iter_mut().chain([&mut block.wo]) {
        l.zw = -3;
        l.w.fill(l.zw);
    }
    block.wo.bias[0] = 42;
    for policy in POLICIES {
        let p = lower_multi_head_parked(&block, policy, &INPUT[..8]).unwrap();
        let w = &p.report.lifecycle;
        assert_eq!(w.parked_weight_words, 0);
        assert_eq!(w.active_weight_words, 0);
        assert_eq!((w.park_ops, w.wake_ops, w.parked_word_steps), (0, 0, 0));
        assert_eq!(w.park_duty_cycle_frac, 0.0);
        assert!(p.source.contains("procedure weight_load\n  skip\n"));
        if policy == TransformerParkPolicy::SharedBank {
            assert!(p.source.contains("procedure mp0_load\n  skip\n"));
        }
        println!("roofline {}", p.report.to_json());
    }
}

#[test]
fn invalid_shape_head_count_and_samples_are_refused() {
    let mut net = stack(1);
    for policy in POLICIES {
        for bad in [&INPUT[..15], &[128; 16], &[-129; 16]] {
            assert!(lower_transformer_parked(&net, policy, bad).is_err());
        }
        assert!(lower_multi_head_parked(&net.blocks[0].attention, policy, &[]).is_err());
    }
    net.blocks[0].attention.num_heads = 0;
    assert!(lower_transformer_parked(&net, POLICIES[0], &INPUT).is_err());
    net.blocks.clear();
    assert!(lower_transformer_parked(&net, POLICIES[1], &INPUT).is_err());
}

#[test]
fn dense_bank_counts_toward_the_store_limit() {
    let mut block = stack(1).blocks.remove(0).attention;
    for l in block.qkv.iter_mut().chain([&mut block.wo]) {
        l.k = 32;
        l.n = 32;
        l.bias = vec![0; 32];
        l.w = vec![1; 32 * 32];
    }
    set_heads(&mut block, 2);
    assert!(matches!(
        lower_multi_head_parked(&block, TransformerParkPolicy::PerLayer, &[0; 64]),
        Err(recant_onnx::ImportError::TooMany {
            what: "store words",
            limit: 4096,
        })
    ));
}

#[test]
fn reuse_one_lowering_for_different_signed_samples() {
    let net = stack(2);
    let mut reversed = INPUT;
    reversed.reverse();
    for policy in POLICIES {
        let p = lower_transformer_parked(&net, policy, &INPUT).unwrap();
        let checked = wf::check(&p.module).unwrap();
        for x in [reversed, [0; 16], [-128; 16], [127; 16]] {
            let start = State::flat(p.layout.vars.len(), &p.layout.store(&x, &p.rom)).unwrap();
            let y = rev_transformer::forward(&net, &x);
            let expected = State::flat(p.layout.vars.len(), &p.layout.store(&y, &p.rom)).unwrap();
            let end = interp::run_state(&checked, Dir::Forward, 16, 0, start.clone()).unwrap();
            assert_eq!(end, expected);
            assert_eq!(
                interp::run_state(&checked, Dir::Backward, 16, 0, end).unwrap(),
                start
            );
        }
    }
}
