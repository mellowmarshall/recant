//! Optimize for a MIR target and compare bounded interpreter runs in both
//! directions. The checks use deterministic differential samples.

use crate::park_safe;
use crate::target_score::Strategy;
use recant_mir::interp::{self, State, Stop, Streams};
use recant_mir::ir::{Dir, Module};
use recant_mir::target::TargetCostModel;
use recant_mir::wf;
use std::fmt;

pub use crate::target_report::{TARGET_OPT_SCHEMA_VERSION, TargetOptMetrics, TargetOptReport};
pub use recant_mir::target::TargetArch;

/// Worker cap and verification inputs for one run or an entire comparison.
#[derive(Clone, Debug)]
pub struct TargetOptConfig {
    /// One forces serial execution. Higher caps use the pipeline's bounded workers.
    pub workers: usize,
    /// Maximum instructions and block ends per direction per sample.
    pub step_limit: u32,
    /// Flat stores in variable then memory order. Empty selects built-in samples.
    pub samples: Vec<Vec<u32>>,
}

impl Default for TargetOptConfig {
    fn default() -> Self {
        Self {
            workers: 1,
            step_limit: 100_000,
            samples: Vec::new(),
        }
    }
}

/// Failure to produce and verify a safe optimized module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOptError {
    /// Input failed MIR well-formedness.
    InvalidInput,
    /// Park, borrow, entry-state or join check failed.
    ParkConflict,
    /// Output failed structural, barrier or cost validation.
    InvalidOutput,
    /// A supplied store has too few register words.
    InvalidSample(usize),
    /// A bounded run exhausted its limit.
    StepLimit(TargetArch, Dir, usize),
    /// A register, flag, memory word, I/O stream or stop differed.
    Mismatch(TargetArch, Dir, usize),
}

impl fmt::Display for TargetOptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput => f.write_str("ill-formed input module"),
            Self::ParkConflict => f.write_str("could not prove active register access"),
            Self::InvalidOutput => f.write_str("optimized module failed validation"),
            Self::InvalidSample(n) => write!(f, "missing register words in sample {n}"),
            Self::StepLimit(t, d, n) => write!(f, "{t} {d:?} exhausted its limit on sample {n}"),
            Self::Mismatch(t, d, n) => write!(f, "{t} {d:?} differed on sample {n}"),
        }
    }
}

impl std::error::Error for TargetOptError {}

#[derive(PartialEq)]
struct Outcome {
    result: Result<State, Stop>,
    at_stop: Option<State>,
    streams: Streams,
}

fn execute(c: &wf::Checked, dir: Dir, start: &State, limit: u32) -> Option<Outcome> {
    let input = Streams {
        input: [0, 1, u32::MAX, 0xa5a5_5a5a].into(),
        ..Streams::default()
    };
    let mut streams = input.clone();
    let result = interp::run_bounded_io(c, dir, limit, start.clone(), &mut streams, |_| {});
    let at_stop = match result {
        Err(Stop::Fuel) => return None,
        Ok(_) => None,
        Err(_) => {
            let mut replay = input;
            let trace =
                interp::run_traced_io(c, dir, (limit, limit), start.clone(), &mut replay, 0);
            trace.store_at_stop
        }
    };
    Some(Outcome {
        result,
        at_stop,
        streams,
    })
}

fn probes(n: usize) -> Vec<Vec<u32>> {
    let edge = [0, 1, u32::MAX, 0x8000_0000, 0x5555_aaaa, 31, 32];
    (0..=edge.len())
        .map(|k| {
            let mut words: Vec<_> = (0..n)
                .map(|i| {
                    if k == 0 {
                        0
                    } else {
                        edge[(k + i) % edge.len()]
                    }
                })
                .collect();
            words.extend(edge);
            words
        })
        .collect()
}

fn verify(
    a: &wf::Checked,
    b: &wf::Checked,
    target: TargetArch,
    config: &TargetOptConfig,
) -> Result<(), TargetOptError> {
    let n = a.module().vars.len();
    let defaults;
    let samples = if config.samples.is_empty() {
        defaults = probes(n);
        &defaults
    } else {
        &config.samples
    };
    for (index, words) in samples.iter().enumerate() {
        let start = State::flat(n, words).ok_or(TargetOptError::InvalidSample(index))?;
        let check = |dir, state: &State| {
            let run = |c: &wf::Checked| {
                execute(c, dir, state, config.step_limit)
                    .ok_or(TargetOptError::StepLimit(target, dir, index))
            };
            let original = run(a)?;
            if original != run(b)? {
                return Err(TargetOptError::Mismatch(target, dir, index));
            }
            Ok(original.result)
        };
        let end = check(Dir::Forward, &start)?;
        let _ = check(Dir::Backward, end.as_ref().unwrap_or(&start))?;
    }
    Ok(())
}

/// Extract under the selected target, validate MIR and park safety and
/// compare full stores and I/O in both directions. A burn's inverse must
/// reach the same horizon with the same pre-stop store.
pub fn optimize_for_target(
    m: &Module,
    target: TargetArch,
    config: &TargetOptConfig,
) -> Result<(Module, TargetOptMetrics), TargetOptError> {
    let model = target.default_model();
    let strategy = Strategy::target(Some(config.workers.max(1)), model.as_ref());
    let (out, report) = park_safe::run(m, strategy, |a, b| verify(a, b, target, config))?;
    Ok((out, TargetOptMetrics::new(target, report)))
}

/// Try bounded leaf expansion and commuting cancellation before target
/// extraction. Charge the complete result against the original input and
/// check both directions against that input, including traps and streams.
pub fn optimize_for_target_extended(
    m: &Module,
    target: TargetArch,
    config: &TargetOptConfig,
) -> Result<(Module, TargetOptMetrics), TargetOptError> {
    extended_with_model(m, target.default_model().as_ref(), config)
}

pub(crate) fn extended_with_model(
    m: &Module,
    model: &dyn TargetCostModel,
    config: &TargetOptConfig,
) -> Result<(Module, TargetOptMetrics), TargetOptError> {
    let target = model.arch();
    let strategy = Strategy::target(Some(config.workers.max(1)), model);
    let (expanded, sites) = crate::inline_opt::inline_leaves(m);
    let (candidate, edits) = crate::swap_cancel::swap_cancel(&expanded);
    let (mut out, mut report) = park_safe::run(&candidate, strategy, |_, _| Ok(()))?;
    let costs = park_safe::prices(m, &out, strategy);
    if let Ok((before, after)) = costs
        && after <= before
    {
        report.cost_before = before;
        report.cost_after = after;
        report.rewrites_applied += sites + edits;
    } else {
        (out, report) = park_safe::run(m, strategy, |_, _| Ok(()))?;
    }
    let original = wf::check(m).map_err(|_| TargetOptError::InvalidInput)?;
    let optimized = wf::check(&out).map_err(|_| TargetOptError::InvalidOutput)?;
    verify(&original, &optimized, target, config)?;
    Ok((out, TargetOptMetrics::new(target, report)))
}

/// Evaluate the same input and verification stores independently on all
/// four targets in canonical order. A failed check aborts the comparison.
pub fn compare_target_optimizations(
    m: &Module,
    config: &TargetOptConfig,
) -> Result<TargetOptReport, TargetOptError> {
    let mut entries = Vec::with_capacity(TargetArch::ALL.len());
    for target in TargetArch::ALL {
        entries.push(optimize_for_target(m, target, config)?.1);
    }
    Ok(TargetOptReport::new(m.main.name.clone(), entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check_pair(left: &str, right: &str, dir: Dir) {
        let make = |body: &str| {
            let source = format!("x y\nprocedure main\n  {body}\n");
            recant_mir::lower::lower(&recant_syntax::parse(&source).unwrap()).unwrap()
        };
        let (a, b) = (make(left), make(right));
        let config = TargetOptConfig {
            samples: vec![vec![0, 7, 3, 3]],
            ..TargetOptConfig::default()
        };
        for t in TargetArch::ALL {
            assert_eq!(
                verify(&wf::check(&a).unwrap(), &wf::check(&b).unwrap(), t, &config),
                Err(TargetOptError::Mismatch(t, dir, 0))
            );
        }
    }

    #[test]
    fn verification_observes_memory_io_and_stores_at_matching_stops() {
        check_pair("x <=> m[0]", "x <=> m[1]", Dir::Forward);
        check_pair("out_commit x", "out_commit y", Dir::Forward);
        check_pair(
            "x += 1; parkz y; wakez y",
            "x += 2; parkz y; wakez y",
            Dir::Forward,
        );
    }

    #[test]
    fn verification_checks_reverse_even_when_forward_stops() {
        check_pair(
            "x += 1; parkz x; wakez x; y += 1",
            "x += 1; parkz x; wakez x; y += 2",
            Dir::Backward,
        );
    }
}
