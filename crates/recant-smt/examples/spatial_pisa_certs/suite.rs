#[path = "networks.rs"]
pub mod networks;

use recant_opt::spatial_mir_opt::Objective::{MinEdp, MinEnergy};
use recant_smt::cert::{Outcome, Verdict};
use recant_smt::spatial_pisa::{Obligation::*, Translation};

pub struct Row {
    pub network: &'static str,
    pub policy: String,
    pub pipeline: &'static str,
    pub property: String,
    pub instructions: usize,
    pub words: usize,
    pub verdict: Verdict,
}

pub fn run() -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for case in networks::cases()? {
        for objective in [None, Some(MinEnergy), Some(MinEdp)] {
            let pipeline = objective.map_or("direct", |o| o.name());
            let t = Translation::new(&case.program, &case.initial, case.policy, objective)?;
            let mut record = |property: String, result: Result<Verdict, String>, mutant: bool| {
                let label = format!("{} {pipeline} {property}", case.name);
                let verdict = result.map_err(|e| format!("{label}: {e}"))?;
                let expected = match &verdict.outcome {
                    Outcome::Proved => !mutant,
                    Outcome::Refuted(model) => mutant && !model.is_empty(),
                    _ => false,
                };
                if !expected || verdict.abstracted || verdict.rlimit == 0 {
                    return Err(format!(
                        "{label}: {:?} (abstracted={}, rlimit={})",
                        verdict.outcome, verdict.abstracted, verdict.rlimit
                    ));
                }
                rows.push(Row {
                    network: case.name,
                    policy: format!("{:?}", case.policy),
                    pipeline,
                    property,
                    instructions: t.image().instruction_count(),
                    words: t.image().memory().words,
                    verdict,
                });
                Ok(())
            };
            for obligation in [Forward, NullGuards, Backward] {
                record(format!("{obligation:?}"), t.prove(obligation), false)?;
            }
            if objective.is_none() {
                for &fault in case.faults {
                    record(format!("{fault:?}"), t.challenge(fault), true)?;
                }
            }
        }
    }
    Ok(rows)
}
