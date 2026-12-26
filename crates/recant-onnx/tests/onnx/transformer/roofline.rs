//! Cross-check the reported footprint and the compiler's static bounds.

use super::parked::{INPUT, POLICIES, set_heads, stack};
use recant_mir::cost_report;
use recant_mir::target::TargetArch;
use recant_onnx::transformer_parked::{
    ParkedTransformerProgram, TransformerParkPolicy, lower_transformer_parked,
};
use recant_onnx::transformer_roofline::{comparison_json, comparison_markdown};

fn verify_counts(p: &ParkedTransformerProgram, layers: usize, heads: usize) {
    let r = &p.report;
    assert_eq!(r.tokens, 2);
    assert_eq!(r.width, 4);
    assert_eq!(r.heads_per_layer, vec![heads; layers]);
    assert_eq!(r.parameter_count, (88 + 23 + 16) * layers);
    assert_eq!(r.total_weight_bits, (88 * 8 * layers) as u64);
    assert_eq!(r.bias_bits, (23 * 32 * layers) as u64);
    assert_eq!(r.normalization_bits, (16 * 32 * layers) as u64);
    assert_eq!(r.rom_bytes, p.rom.words.len() * 4);
    assert_eq!(r.ancilla_words, 57);
    let words = match r.policy {
        TransformerParkPolicy::SharedBank => 12,
        TransformerParkPolicy::PerLayer => 48 * layers,
    };
    let w = &r.lifecycle;
    assert_eq!(w.parked_weight_words, words);
    assert_eq!(r.parked_storage_bytes, words * 4);
    assert_eq!(p.module.vars.len(), 16 + r.ancilla_words + words);
    assert_eq!(w.active_weight_words, 1);
    assert_eq!(r.active_weight_bytes, 4);
    assert_eq!(w.park_ops, w.wake_ops);
    assert!(w.park_ops > words as u64);
    assert_eq!(w.burn_sites, 0);
    assert!(
        w.forward_parity_verified && w.scratch_zero_verified && w.backward_restoration_verified
    );
    let blocks = p
        .module
        .main
        .blocks
        .iter()
        .chain(p.module.procs.iter().flat_map(|p| &p.blocks));
    assert_eq!(r.block_count, blocks.clone().count());
    assert_eq!(
        r.instruction_count,
        blocks.map(|b| b.body.len()).sum::<usize>()
    );
    assert!(r.instruction_count > 0);
    let cost = cost_report::report(&p.module);
    assert_eq!(r.provenance, cost.provenance);
    assert!(!r.provenance.measured_hardware_energy);
    let targets = [
        TargetArch::PisaT,
        TargetArch::Adiabatic2Lal,
        TargetArch::OpticalMzi,
    ];
    assert_eq!(r.projections.len(), targets.len());
    for (arch, projection) in targets.into_iter().zip(&r.projections) {
        assert_eq!(cost.main.arch_projection(arch), Some(projection));
        assert_eq!(projection.projection.burn_penalty, 0);
        assert!(projection.total_cost > 0 && projection.projection.depth > 0);
    }
}

#[test]
fn footprint_matches_compiler() {
    for policy in POLICIES {
        let p = lower_transformer_parked(&stack(1), policy, &INPUT).unwrap();
        verify_counts(&p, 1, 2);
    }
}

#[test]
fn depth_and_head_sweep() {
    let mut reports = Vec::new();
    for heads in [1, 2, 4] {
        for policy in POLICIES {
            let mut last = 0.0;
            for layers in [1, 2, 4] {
                let mut net = stack(layers);
                for b in &mut net.blocks {
                    set_heads(&mut b.attention, heads);
                }
                let p = lower_transformer_parked(&net, policy, &INPUT).unwrap();
                verify_counts(&p, layers, heads);
                let duty = p.report.lifecycle.park_duty_cycle_frac;
                assert!(
                    duty > last && duty < 1.0,
                    "{heads} heads, {policy:?}, {layers} layers: {last} to {duty}"
                );
                last = duty;
                reports.push(p.report);
            }
        }
    }
    let json = comparison_json(&reports);
    let md = comparison_markdown(&reports);
    assert_eq!(json, comparison_json(&reports));
    assert_eq!(md, comparison_markdown(&reports));
    assert_eq!(md.matches("| optical-mzi |").count(), reports.len());
    assert_eq!(md.matches("| SharedBank |").count(), 9);
    assert_eq!(md.matches("| PerLayer |").count(), 9);
    assert_eq!(
        json.matches(r#""classification":"ZeroBurn""#).count(),
        reports.len()
    );
    assert_eq!(comparison_json(&[]), "[]\n");
    println!("sweep {json}");
    println!("BEGIN TABLE\n{md}END TABLE");
}

#[test]
fn render_controls_and_nonfinite_duty() {
    let mut r = lower_transformer_parked(&stack(1), POLICIES[0], &INPUT)
        .unwrap()
        .report;
    let controls: String = (0..=31).map(char::from).collect();
    r.name = format!("model\\|x`&<b>Ω\"{controls}\x7f");
    let md = r.to_markdown();
    assert_eq!(md, r.to_markdown());
    assert!(md.contains(r#"model\\\|x\`&amp;&lt;b&gt;Ω""#));
    assert!(md.contains(r"\u0000\u0001"));
    assert!(md.contains(r"\u0009\n\u000b\u000c\r"));
    assert!(md.contains(r"\u001f\u007f"));
    assert!(!md.chars().any(|c| c.is_control() && c != '\n'));
    assert_eq!(
        md.lines().filter(|line| line.contains("model\\")).count(),
        1
    );
    let json = r.to_json();
    assert_eq!(json, r.to_json());
    assert!(json.contains(r#"model\\|x`&<b>Ω\"\u0000\u0001"#));
    assert!(json.contains(r"\b\t\n\u000b\f\r"));
    for text in [&json, &md] {
        assert!(text.contains("[I] UNCALIBRATED analytical model"));
    }
    assert!(json.contains(&format!(
        r#""park_duty_cycle_frac":{},"#,
        r.lifecycle.park_duty_cycle_frac
    )));
    println!("roofline {json}");
    for nonfinite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        r.lifecycle.park_duty_cycle_frac = nonfinite;
        let json = r.to_json();
        assert!(json.contains(r#""park_duty_cycle_frac":null"#));
        assert!(r.to_markdown().contains("| null |"));
        println!("roofline {json}");
    }
}
