//! Shared differential driver for the integration tests and report binary.

use recant_ast::runs::{IoRun, Outcome, runs_with_io};
use recant_mir::interp::{State, Stop, Streams, run_seen_io};
use recant_mir::ir::{Dir, Module};
use recant_mir::spatial::{self, SchedulePolicy, SpatialError, exec_backward, exec_forward};
use recant_mir::spatial_ast::{LoweredSpatialProgram, SpatialAstError, lower_program};
use recant_mir::{lower, spatial_declarations, wf};

pub const FIXTURES: [(&str, &str, usize); 4] = [
    (
        "pipeline_2stage",
        include_str!("../../../../spec/lang/ed2028/pipeline_2stage.rc"),
        2,
    ),
    (
        "hetero_links",
        include_str!("../../../../spec/lang/ed2028/hetero_links.rc"),
        1,
    ),
    (
        "fft_islands",
        include_str!("../../../../spec/lang/ed2028/fft_islands.rc"),
        4,
    ),
    (
        "commit_horizon",
        include_str!("../../../../spec/lang/ed2028/commit_horizon.rc"),
        1,
    ),
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub inputs: usize,
    pub forward: usize,
    pub reversed: usize,
    pub refused: usize,
    pub guards: usize,
}

pub fn compile(src: &str) -> (LoweredSpatialProgram, Module) {
    let ast = recant_syntax::contracts::parse(src).unwrap();
    let graph = recant_syntax::spatial::parse(src).unwrap();
    let direct = lower_program(&ast.program, &spatial_declarations!(ast, graph)).unwrap();
    spatial::wf::check(&direct.program).unwrap();
    let oracle = recant_syntax::parse_checked(src).unwrap();
    assert_eq!(oracle, ast.program);
    (direct, lower::lower(&oracle).unwrap())
}

pub fn compare(
    direct: &LoweredSpatialProgram,
    checked: &wf::Checked<'_>,
    flat: &[u32],
    vector: Option<&IoRun>,
    counts: &mut Counts,
) {
    counts.inputs += 1;
    let mut streams = Streams::default();
    let mut limits = (32, 0);
    if let Some(v) = vector {
        limits = (v.run.fuel, v.run.budget);
        streams.input.extend(&v.input);
    }
    let start = State::flat(checked.module().vars.len(), flat).unwrap();
    let result = run_seen_io(
        checked,
        Dir::Forward,
        limits,
        start.clone(),
        &mut streams,
        |_| {},
    );
    if let Some(v) = vector {
        assert_eq!(streams.output, v.output);
        match &v.run.want {
            Outcome::Ok(words) => {
                assert_eq!(result.as_ref().unwrap().words(), *words);
                assert_eq!(v.run.horizon, !direct.commit_order.is_empty());
            }
            Outcome::Stop(stop) => {
                assert_eq!(result, Err(Stop::Assert));
                assert_eq!(stop, Stop::Assert.name());
                for policy in SchedulePolicy::ALL {
                    let attempt = direct
                        .initial_state(flat)
                        .and_then(|state| Ok(exec_forward(&direct.program, &state, policy)?));
                    assert!(matches!(
                        attempt,
                        Err(SpatialAstError::Spatial(
                            SpatialError::CapacityExceeded(_) | SpatialError::NonZeroTarget(_, _)
                        ))
                    ));
                    counts.guards += 1;
                }
                return;
            }
        }
    }
    let end = result.unwrap();
    let output = streams.clone();
    let back = run_seen_io(
        checked,
        Dir::Backward,
        limits,
        end.clone(),
        &mut streams,
        |_| {},
    );
    if direct.commit_order.is_empty() {
        assert_eq!(back, Ok(start));
    } else {
        assert_eq!(back, Err(Stop::Horizon));
    }
    assert_eq!(streams, output);
    let initial = direct.initial_state(flat).unwrap();
    let expected = direct.project(&end.words()).unwrap();
    let mut logs = None;
    for policy in SchedulePolicy::ALL {
        let run = exec_forward(&direct.program, &initial, policy).unwrap();
        assert_eq!(run.state, expected, "{policy:?} with {flat:?}");
        assert_eq!(direct.final_store(flat, &run).unwrap(), end.words());
        let observed = (run.transfers.clone(), run.committed.clone());
        assert_eq!(logs.get_or_insert_with(|| observed.clone()), &observed);
        assert_eq!(direct.output_words(&run).unwrap(), output.output);
        counts.forward += 1;
        for inverse in SchedulePolicy::ALL {
            let undone = exec_backward(&direct.program, &run.state, inverse);
            if direct.commit_order.is_empty() {
                let undone = undone.unwrap();
                assert_eq!(undone.state, initial, "{policy:?}/{inverse:?}");
                assert_eq!(undone.schedule.len(), run.schedule.len());
                assert!(undone.committed.is_empty());
                counts.reversed += 1;
            } else {
                assert_eq!(
                    undone,
                    Err(SpatialError::IrreversibleCommit(direct.commit_order[0]))
                );
                counts.refused += 1;
            }
        }
    }
}

/// Exact checked-in vectors, eight boundary patterns and 32 reproducible
/// full-width pseudo-random inputs. FFT also varies both accumulators.
pub fn exercise(src: &str, inputs: usize) -> (LoweredSpatialProgram, Counts) {
    let (direct, module) = compile(src);
    let checked = wf::check(&module).unwrap();
    let mut counts = Counts::default();
    for v in runs_with_io(src).unwrap() {
        compare(&direct, &checked, &v.run.start, Some(&v), &mut counts);
    }
    let limits = [
        0,
        1,
        2,
        u32::MAX,
        i32::MAX as u32,
        1 << 31,
        0xaaaa_aaaa,
        0x5555_5555,
    ];
    let mut seed = 0xa721_0fed_u32;
    for n in 0..limits.len() + 32 {
        let mut flat = vec![0; direct.flat_words];
        for (i, word) in flat[..inputs].iter_mut().enumerate() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *word = if n < limits.len() {
                limits[(n + i) % limits.len()]
            } else {
                seed
            };
        }
        compare(&direct, &checked, &flat, None, &mut counts);
    }
    (direct, counts)
}
