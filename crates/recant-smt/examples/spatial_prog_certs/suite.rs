#[path = "networks.rs"]
pub mod networks;

use recant_mir::spatial::{LinkKind, RegionId, SpatialProgram};
use recant_mir::target::TargetArch;
use recant_smt::cert::{Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::spatial_l13_cert::SPATIAL_RLIMIT;
use recant_smt::spatial_prog::{
    SchedulePolicy::*, prove_rewrite_equivalence_in, prove_roundtrip_identity_in,
    prove_schedule_invariance_in,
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
    live: bool,
) -> Result<(), String> {
    let expected = match &verdict.outcome {
        Outcome::Proved => claim != "mutant",
        Outcome::Refuted(model) => claim == "mutant" && !model.is_empty(),
        _ => false,
    };
    let bad_rlimit = (live && verdict.rlimit == 0) || verdict.rlimit > SPATIAL_RLIMIT;
    if !expected || bad_rlimit || verdict.abstracted {
        return Err(format!(
            "{network} {claim} {policies}: {:?} (rlimit={})",
            verdict.outcome, verdict.rlimit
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

fn reversible(
    cache: &Cache,
    live: bool,
    rows: &mut Vec<Row>,
    name: &str,
    program: &SpatialProgram,
) -> Result<(), String> {
    for other in [ReverseRoundRobin, HighestChannelFirst, DrainConsumerFirst] {
        record(
            rows,
            name,
            "schedule",
            format!("RoundRobin / {other:?}"),
            prove_schedule_invariance_in(cache, program, RoundRobin, other, &[])?,
            live,
        )?;
        record(
            rows,
            name,
            "roundtrip",
            format!("{other:?} / HighestChannelFirst"),
            prove_roundtrip_identity_in(cache, program, other, HighestChannelFirst, &[])?,
            live,
        )?;
    }
    Ok(())
}

pub fn run_in(cache: &Cache, live: bool) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    reversible(cache, live, &mut rows, "linear", &networks::linear())?;
    reversible(cache, live, &mut rows, "diamond", &networks::diamond())?;
    reversible(
        cache,
        live,
        &mut rows,
        "heterogeneous",
        &networks::pipeline(),
    )?;
    for n in 1..=4 {
        reversible(
            cache,
            live,
            &mut rows,
            &format!("wrap_n{n}"),
            &networks::burst(n, 32),
        )?;
    }
    for bits in [8, 16] {
        reversible(
            cache,
            live,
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
            prove_schedule_invariance_in(cache, &horizon, RoundRobin, other, &[])?,
            live,
        )?;
    }
    match prove_roundtrip_identity_in(cache, &horizon, RoundRobin, ReverseRoundRobin, &[]) {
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
            prove_rewrite_equivalence_in(
                cache,
                &networks::burst(4, 32),
                &resized,
                HighestChannelFirst,
                &[],
            )?,
            live,
        )?;
    }
    let mut folded = networks::linear();
    folded.regions[1].ops.remove(0);
    record(
        &mut rows,
        "remove_full_turn",
        "rewrite",
        "RoundRobin".into(),
        prove_rewrite_equivalence_in(
            cache,
            &networks::linear(),
            &folded,
            RoundRobin,
            &[(RegionId(1), 0)],
        )?,
        live,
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
            prove_rewrite_equivalence_in(cache, &baseline, &mutant, RoundRobin, mask)?,
            live,
        )?;
    }
    Ok(rows)
}
