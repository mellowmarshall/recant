//! Real RV32IM stages, finite credit schedules and whole-machine replay.

#[path = "../examples/spatial/mod.rs"]
pub mod spatial;

use recant_lift::spatial::{
    Frontend, LiftError as Error, LiftReport, Pipeline, Port, lift_pipeline,
};
use recant_lift::{Contract, target::Target};
use recant_mir::spatial::{ChannelId, ChannelOp, RegionId, SpatialError, wf};
use spatial::{cases, native, replay};

#[test]
fn native_scalar_spatial_and_pisa_t_agree_on_every_word() {
    let expected: [&[u32]; 4] = [
        &[3346253683, 3354642419, 758132016],
        &[2147483648, 167772160, 2130706432],
        &[1732214931],
        &[2143256511, 3595294283],
    ];
    for (case, words) in cases().into_iter().zip(expected) {
        let (_, lift, witness) = case.run();
        let program = lift.program();
        wf::check(program).unwrap();
        assert_eq!(witness.outputs, words, "{}", case.name);
        assert_eq!(witness.backward.state, witness.initial);
        assert_eq!(program.invert().unwrap().invert().unwrap(), *program);
        assert_eq!(lift.schedule(), witness.forward.schedule);
        assert_eq!(lift.schedule().len(), witness.backward.schedule.len());
        assert_eq!(program.regions.len(), case.spec.stages.len());
        assert_eq!(program.topology.channels.len(), case.spec.edges.len());
        for (region, island) in program.topology.regions.iter().zip(lift.islands()) {
            assert_eq!(island.target, Target::Riscv32);
            assert_eq!(island.lifted.contract, Contract::Copy);
            assert!(island.lifted.stats.llvm_instructions > 0);
            let regs = &witness.forward.state.registers[&region.id];
            for f in 0..island.firings {
                let base = f * island.frame_words;
                let frame = &regs[base..base + island.frame_words];
                for (i, &word) in frame.iter().enumerate().skip(island.inputs.len()) {
                    if !island
                        .lifted
                        .outputs
                        .iter()
                        .zip(&island.outputs)
                        .any(|(&slot, port)| i == slot && port.is_none())
                    {
                        assert_eq!(word, 0, "{} register {}", region.name, base + i);
                    }
                }
            }
            assert!(
                regs[island.firings * island.frame_words..]
                    .iter()
                    .all(|&w| w == 0)
            );
        }
        assert!(witness.forward.committed.is_empty());
        for (ch, edge) in program.topology.channels.iter().zip(&case.spec.edges) {
            assert_eq!(
                (ch.word_bits, ch.capacity, ch.link),
                (edge.bits, edge.capacity, edge.link)
            );
            assert!(witness.forward.state.channels[&ch.id].is_empty());
            let sent = &witness.forward.transfers[&ch.id];
            assert!(!sent.is_empty());
            assert_eq!(
                sent.iter().rev().copied().collect::<Vec<_>>(),
                witness.backward.transfers[&ch.id]
            );
        }
    }
}

#[test]
fn source_preserves_endpoint_ownership_and_schedule() {
    for case in cases() {
        let lift = lift_pipeline(&case.spec).unwrap();
        let source = lift.source();
        assert_eq!(source, lift_pipeline(&case.spec).unwrap().source());
        assert!(source.starts_with("edition \"2028\";\n\nregion "));
        assert!(source.ends_with("}\n"));
        assert!(!source.contains("commit "));
        assert!(source.lines().all(|line| line.trim_end() == line));
        let (declarations, main) = source.split_once("\nfn main() {\n").unwrap();
        for stage in &case.spec.stages {
            assert!(declarations.contains(&format!("region {} at ", stage.name)));
        }
        for edge in &case.spec.edges {
            let decl = format!(
                "channel {}: Stream<u{}, {}> from {} to {} via {};",
                edge.name,
                edge.bits,
                edge.capacity,
                edge.source,
                edge.sink,
                edge.link.name()
            );
            assert!(declarations.contains(&decl), "{decl}");
            for verb in ["send", "recv"] {
                assert_eq!(
                    declarations
                        .matches(&format!("{verb} {}, r", edge.name))
                        .count(),
                    1
                );
            }
        }
        let mut pc = vec![0; case.spec.stages.len()];
        let mut calls = Vec::new();
        for owner in lift.schedule() {
            let i = owner.0 as usize;
            let op = lift.program().regions[i].ops[pc[i]];
            pc[i] += 1;
            if let ChannelOp::Recv { channel, .. } | ChannelOp::Send { channel, .. } = op {
                calls.push(format!(
                    "  cant {}::transfer{}();",
                    case.spec.stages[i].name, channel.0
                ));
            }
        }
        assert_eq!(
            main.lines()
                .filter(|l| l.contains("::transfer"))
                .collect::<Vec<_>>(),
            calls
        );
        assert!(source.contains(" ^= r"));
    }
}

#[test]
fn burst_order_is_independent_of_declaration_order() {
    let [_, _, _, mut case] = cases();
    case.spec.stages.reverse();
    let (_, lift, w) = case.run();
    assert_eq!(w.outputs, [2143256511, 3595294283]);
    assert_eq!(
        w.forward.transfers[&ChannelId(0)],
        [32768, 32767, 0xd5aa, 0x321]
    );
    assert_eq!(w.forward.transfers[&ChannelId(1)].len(), 2);
    assert_eq!(lift.program().topology.regions[0].name, "Fold");
    assert_eq!(w.initial.registers[&RegionId(2)][0], 0);
}

#[test]
fn real_clang_rv32im_chain() {
    let [mut case, ..] = cases();
    case.spec.stages[0].frontend = Frontend::Clang;
    case.spec.stages[0].ir = include_str!("data/clang_c99/kernels_rv32im.ll");
    case.spec.stages[0].function = "xorshift32";
    let lift = lift_pipeline(&case.spec).unwrap();
    let witness = lift
        .verify(&case.args, |func, args| {
            if func == "xorshift32" {
                Some(vec![recant_lift_suite::hash::xorshift32(args[0])])
            } else {
                native(func, args)
            }
        })
        .unwrap();
    replay(&lift, &witness);
}

fn rejected(change: impl FnOnce(&mut Pipeline<'static>)) -> Error {
    let [mut case, ..] = cases();
    change(&mut case.spec);
    lift_pipeline(&case.spec).unwrap_err()
}

#[test]
fn malformations_fail_before_execution() {
    assert_eq!(rejected(|p| p.stages.clear()), Error::Disconnected);
    assert_eq!(
        rejected(|p| p.edges[0].capacity = u32::MAX as usize),
        Error::Limit
    );
    assert_eq!(
        rejected(|p| p.stages[1].name = "Advance"),
        Error::Name("Advance".into())
    );
    assert_eq!(
        rejected(|p| p.edges.push(p.edges[0])),
        Error::Name("words".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].name = "Mix"),
        Error::Name("Mix".into())
    );
    for bad in ["", "8bad", "junk;\nfn main()", "send", "☃"] {
        assert_eq!(rejected(|p| p.edges[0].name = bad), Error::Name(bad.into()));
    }
    assert_eq!(
        rejected(|p| p.edges[0].capacity = 0),
        Error::Channel("words".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].bits = 64),
        Error::Channel("words".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].bits = 16),
        Error::Signature("words".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].source = "Ghost"),
        Error::Unknown("Ghost".into())
    );
    assert_eq!(
        rejected(|p| p.stages[1].inputs[0] = Port::Stream("missing")),
        Error::Unknown("missing".into())
    );
    assert_eq!(
        rejected(|p| p.edges[0].sink = "Advance"),
        Error::Spatial(SpatialError::SelfLoop(ChannelId(0)))
    );
    assert_eq!(
        rejected(|p| p.stages[0].inputs.clear()),
        Error::Signature("Advance".into())
    );
    assert_eq!(
        rejected(|p| p.stages[1].outputs.clear()),
        Error::Signature("Mix".into())
    );
    assert_eq!(
        rejected(|p| p.stages[0].firings = 0),
        Error::Balance("Advance".into())
    );
    assert_eq!(
        rejected(|p| p.stages[1].firings = 2),
        Error::Balance("words".into())
    );
    assert_eq!(
        rejected(|p| p.stages[1].inputs[0] = Port::External),
        Error::Balance("words".into())
    );
    assert_eq!(
        rejected(|p| {
            p.stages[0].outputs[0] = Port::External;
            p.stages[1].inputs[0] = Port::External;
        }),
        Error::Balance("words".into())
    );
    assert_eq!(
        rejected(|p| {
            p.stages[0].firings = usize::MAX;
            p.stages[1].firings = usize::MAX;
        }),
        Error::Limit
    );
    assert!(matches!(
        rejected(|p| p.stages[0].function = "stages::absent"),
        Error::Lift(..)
    ));
    assert!(matches!(
        rejected(|p| p.stages[0].ir = "invalid module"),
        Error::Lift(..)
    ));
    assert!(matches!(
        rejected(|p| {
            p.stages[0].ir = include_str!("../../recant-lift-kernels/ir32/suite.ll");
            p.stages[0].function = "suite::hash::fmix32";
        }),
        Error::Unsupported(_)
    ));
}

#[test]
fn cycles_islands_and_competing_endpoints_fail_closed() {
    assert_eq!(
        rejected(|p| {
            let mut back = p.edges[0];
            back.name = "feedback";
            std::mem::swap(&mut back.source, &mut back.sink);
            p.edges.push(back);
            p.stages[1].outputs[0] = Port::Stream("feedback");
            p.stages[0].inputs[0] = Port::Stream("feedback");
        }),
        Error::Cycle
    );
    assert_eq!(
        rejected(|p| {
            let mut spare = p.stages[0].clone();
            spare.name = "Spare";
            p.stages.push(spare);
        }),
        Error::Disconnected
    );
    assert_eq!(
        rejected(|p| p.stages[1].outputs[0] = Port::Stream("words")),
        Error::Ownership("words".into())
    );
    assert_eq!(
        rejected(|p| p.stages[0].inputs[0] = Port::Stream("words")),
        Error::Ownership("words".into())
    );
    let [_, mut case, ..] = cases();
    case.spec.stages[2].function = "stages::advance";
    assert_eq!(
        lift_pipeline(&case.spec).unwrap_err(),
        Error::Signature("codes".into())
    );
}

#[test]
fn balanced_dag_can_deadlock_on_credit() {
    use Port::Stream;
    let [_, _, mut case, _] = cases();
    let p = &mut case.spec;
    p.stages.remove(2);
    p.edges.pop();
    p.stages[0].firings = 2;
    p.stages[1] = p.stages[0].clone();
    p.stages[1].name = "Rotate";
    p.stages[1].firings = 1;
    p.stages[1].inputs = vec![Stream("right"); 2];
    p.stages[1].outputs = vec![Stream("rotated"); 2];
    p.stages[2].inputs = vec![Stream("rotated"), Stream("left")];
    p.stages[2].firings = 2;
    p.edges[0].sink = "Join";
    p.edges[1].sink = "Rotate";
    assert_eq!(
        lift_pipeline(p).unwrap_err(),
        Error::Spatial(SpatialError::Deadlock)
    );
    p.edges[0].capacity = 2;
    case.args.extend([7, 13]);
    case.run();
}

#[test]
fn input_reference_and_backend_mismatches_are_refused() {
    let [_, _, _, case] = cases();
    let lift = lift_pipeline(&case.spec).unwrap();
    for args in [&[0, 0, 0, 65536][..], &[0, 1, 2], &[1, 2, 3, 4, 5]] {
        assert_eq!(lift.initial(args), Err(Error::Inputs));
    }
    assert!(matches!(
        lift.verify(&case.args, |_, _| Some(vec![1])),
        Err(Error::Reference(_))
    ));
    let witness = lift.verify(&case.args, native).unwrap();
    let mut run = replay(&lift, &witness);
    let report = |run: &recant_backend::spatial::SpatialRun| {
        LiftReport::checked(
            "burst",
            &lift,
            &witness,
            &run.execution,
            run.forward_steps,
            run.backward_steps,
        )
    };
    run.backward_steps -= 1;
    assert_eq!(report(&run), Err(Error::Mismatch));
    run.backward_steps += 1;
    run.execution.transfers.clear();
    assert_eq!(report(&run), Err(Error::Mismatch));
}

#[test]
fn both_reports_escape_labels_and_preserve_exact_counts() {
    let [mut case, ..] = cases();
    case.name = "a|`\\\"\n\r\t\0\u{1f}<b>&_[]*~λ";
    let (row, _, _) = case.run();
    let rows = [row];
    let json = LiftReport::json(&rows);
    assert!(
        json.contains(r#"a|`\\\"\u000a\u000d\u0009\u0000\u001f\u003cb\u003e\u0026_[]*~λ"#),
        "{json}"
    );
    assert!(json.contains(r#""stages":2,"firings":6,"channels":1,"transfers":3"#));
    assert!(json.contains(r#""outputs":[3346253683, 3354642419, 758132016]"#));
    assert_eq!(json.lines().count(), 1);
    let md = LiftReport::markdown(&rows);
    assert_eq!(md.lines().count(), 7);
    assert!(
        md.contains(r#"a\|\`\\\"     &lt;b&gt;&amp;\_\[\]\*\~λ"#),
        "{md}"
    );
    assert!(md.contains("| 2 | 6 | 1 | 3 | 18 | 51 |"));
}

#[test]
fn register_addition_propagates_carries_across_the_word() {
    let [_, _, mut case, _] = cases();
    case.spec.stages[0].function = "outputs::swap_add";
    let lift = lift_pipeline(&case.spec).unwrap();
    for args in [
        [1, 1],
        [1, u32::MAX],
        [u32::MAX, u32::MAX],
        [0x12345678, 0x9abcdef0],
    ] {
        let witness = lift
            .verify(&args, |func, args| {
                if func == "outputs::swap_add" {
                    let (x, y) = spatial::outputs::swap_add(args[0], args[1]);
                    Some(vec![x, y])
                } else {
                    native(func, args)
                }
            })
            .unwrap();
        replay(&lift, &witness);
    }
}
