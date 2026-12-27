#[path = "networks.rs"]
pub mod networks;

use recant_mir::spatial::{LinkKind, RegionId, SpatialProgram};
use recant_mir::target::TargetArch;
use recant_smt::cert::{Outcome, Verdict};
use recant_smt::spatial_prog::{
    SchedulePolicy::*, prove_rewrite_equivalence, prove_roundtrip_identity,
    prove_schedule_invariance,
};

pub struct Row {
    pub network: String,
    pub claim: &'static str,
    pub policies: String,
    pub verdict: Verdict,
}

fn record(
    rows: &mut Vec<Row>,
    network: &str,
    claim: &'static str,
    policies: String,
    verdict: Verdict,
) -> Result<(), String> {
    let expected = match &verdict.outcome {
        Outcome::Proved => claim != "mutant",
        Outcome::Refuted(model) => claim == "mutant" && !model.is_empty(),
        _ => false,
    };
    if !expected || verdict.rlimit > 2_000_000 || verdict.abstracted {
        return Err(format!(
            "{network} {claim} {policies}: {:?}",
            verdict.outcome
        ));
    }
    rows.push(Row {
        network: network.into(),
        claim,
        policies,
        verdict,
    });
    Ok(())
}

fn reversible(rows: &mut Vec<Row>, name: &str, program: &SpatialProgram) -> Result<(), String> {
    for other in [ReverseRoundRobin, HighestChannelFirst, DrainConsumerFirst] {
        record(
            rows,
            name,
            "schedule",
            format!("RoundRobin / {other:?}"),
            prove_schedule_invariance(program, RoundRobin, other, &[])?,
        )?;
        record(
            rows,
            name,
            "roundtrip",
            format!("{other:?} / HighestChannelFirst"),
            prove_roundtrip_identity(program, other, HighestChannelFirst, &[])?,
        )?;
    }
    Ok(())
}

pub fn run() -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    reversible(&mut rows, "linear", &networks::linear())?;
    reversible(&mut rows, "diamond", &networks::diamond())?;
    reversible(&mut rows, "heterogeneous", &networks::pipeline())?;
    for n in 1..=4 {
        reversible(&mut rows, &format!("wrap_n{n}"), &networks::burst(n, 32))?;
    }
    for bits in [8, 16] {
        reversible(
            &mut rows,
            &format!("narrow_w{bits}"),
            &networks::burst(3, bits),
        )?;
    }
    let horizon = networks::horizon();
    for other in [ReverseRoundRobin, HighestChannelFirst, DrainConsumerFirst] {
        record(
            &mut rows,
            "commit",
            "schedule",
            format!("RoundRobin / {other:?}"),
            prove_schedule_invariance(&horizon, RoundRobin, other, &[])?,
        )?;
    }
    match prove_roundtrip_identity(&horizon, RoundRobin, ReverseRoundRobin, &[]) {
        Err(e) if e.contains("IrreversibleCommit") => (),
        _ => return Err("commit horizon was not refused".into()),
    }
    for n in [2, 3] {
        let mut resized = networks::burst(n, 32);
        resized.topology.channels[0].link = LinkKind::OpticalWdm;
        resized.topology.regions[0].arch = TargetArch::OpticalMzi;
        record(
            &mut rows,
            &format!("resize_4_to_{n}"),
            "rewrite",
            "HighestChannelFirst".into(),
            prove_rewrite_equivalence(&networks::burst(4, 32), &resized, HighestChannelFirst, &[])?,
        )?;
    }
    let mut folded = networks::linear();
    folded.regions[1].ops.remove(0);
    record(
        &mut rows,
        "remove_full_turn",
        "rewrite",
        "RoundRobin".into(),
        prove_rewrite_equivalence(
            &networks::linear(),
            &folded,
            RoundRobin,
            &[(RegionId(1), 0)],
        )?,
    )?;
    for (name, baseline, mutant) in networks::mutants() {
        let mask: &[(RegionId, usize)] = match name {
            "short_receipt" => &[(RegionId(0), 2), (RegionId(1), 0)],
            "dirty_target" => &[(RegionId(1), 0)],
            _ => &[],
        };
        record(
            &mut rows,
            name,
            "mutant",
            "RoundRobin".into(),
            prove_rewrite_equivalence(&baseline, &mutant, RoundRobin, mask)?,
        )?;
    }
    Ok(rows)
}
