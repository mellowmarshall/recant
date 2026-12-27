#![doc = "Non-vacuous program certificates decided by the live pinned Z3."]

use super::encode::{Encoding, Registers, Trace, encode};
use super::{SchedulePolicy, replay, schedule};
use crate::cert::{Cex, Outcome, Verdict};
use crate::cert_cache::Cache;
use crate::smtlib::{Script, and, app, eq, lit, not};
use crate::solver::Z3;
use crate::spatial_l13_cert::{SPATIAL_RLIMIT, decide_in, make_cert};
use recant_mir::spatial::{RegionId, SpatialProgram};
use std::collections::BTreeMap;

fn mask(
    script: &mut Script,
    inputs: &Registers,
    zero_mask: &[(RegionId, usize)],
) -> Result<(), String> {
    for &(id, idx) in zero_mask {
        let word = inputs
            .get(&id)
            .and_then(|regs| regs.get(idx))
            .ok_or_else(|| format!("invalid zero mask register {id:?}[{idx}]"))?;
        script.assert(&eq(word, &lit(32, 0)));
    }
    Ok(())
}

fn equal_words<K: Ord>(a: &BTreeMap<K, Vec<String>>, b: &BTreeMap<K, Vec<String>>) -> String {
    if a.keys().ne(b.keys()) {
        return "false".into();
    }
    let mut equal = Vec::new();
    for (left, right) in a.values().zip(b.values()) {
        if left.len() != right.len() {
            return "false".into();
        }
        equal.extend(left.iter().zip(right).map(|(x, y)| eq(x, y)));
    }
    and(&equal)
}

fn prove(
    cache: &Cache,
    name: &str,
    inputs: Registers,
    premises: &Script,
    mut script: Script,
    claim: String,
    verify: impl FnOnce(&Cex) -> Result<(), String>,
) -> Result<Verdict, String> {
    script.assert_named("spatial_divergence", &not(&claim));
    let names = inputs.into_values().flatten().collect();
    let cert = make_cert(name.into(), premises, &script, names);
    let result = decide_in(&Z3::from_env()?, cache, &cert, SPATIAL_RLIMIT)?;
    if let Outcome::Refuted(model) = &result.outcome {
        verify(model)?;
    }
    Ok(result)
}

fn compare(
    cache: &Cache,
    name: &str,
    left: (&SpatialProgram, SchedulePolicy),
    right: (&SpatialProgram, SchedulePolicy),
    zero_mask: &[(RegionId, usize)],
) -> Result<Verdict, String> {
    let Encoding {
        mut script,
        inputs,
        output: a,
    } = encode(left.0, left.1)?;
    let order = schedule(right.0, right.1).map_err(|e| e.to_string())?;
    let topology = &right.0.topology;
    let mut b = Trace::new(right.0, &inputs);
    if inputs.len() != topology.regions.len()
        || topology
            .regions
            .iter()
            .any(|r| inputs.get(&r.id).map(Vec::len) != Some(r.local_words))
        || a.channels.keys().ne(b.channels.keys())
    {
        return Err("spatial rewrite changes the state interface".into());
    }
    mask(&mut script, &inputs, zero_mask)?;
    let ok = a.no_trap();
    let mut premises = script.clone();
    premises.assert_named("baseline_runs", &ok);
    b.run(&mut script, right.0, right.1, order)?;
    let same = and(&[
        equal_words(&a.registers, &b.registers),
        equal_words(&a.resident(), &b.resident()),
        equal_words(&a.committed, &b.committed),
    ]);
    let claim = and(&[eq(&ok, &b.no_trap()), app("=>", &[&ok, &same])]);
    prove(cache, name, inputs, &premises, script, claim, |model| {
        replay::compare(left, right, model, zero_mask)
    })
}

/// Compare the domains of two schedules and their complete observable
/// outputs on every successful input satisfying the optional zero mask.
pub fn prove_schedule_invariance(
    program: &SpatialProgram,
    policy_a: SchedulePolicy,
    policy_b: SchedulePolicy,
    zero_mask: &[(RegionId, usize)],
) -> Result<Verdict, String> {
    prove_schedule_invariance_in(&Cache::standard(), program, policy_a, policy_b, zero_mask)
}

/// [`prove_schedule_invariance`] using an explicit certificate cache (such as [`Cache::live`]).
pub fn prove_schedule_invariance_in(
    cache: &Cache,
    program: &SpatialProgram,
    policy_a: SchedulePolicy,
    policy_b: SchedulePolicy,
    zero_mask: &[(RegionId, usize)],
) -> Result<Verdict, String> {
    compare(
        cache,
        "spatial_schedule",
        (program, policy_a),
        (program, policy_b),
        zero_mask,
    )
}

/// Compare two programs with the same register and channel IDs. Both
/// widening and narrowing the successful input domain count as changes.
/// The first solver check requires a successful baseline execution.
pub fn prove_rewrite_equivalence(
    baseline: &SpatialProgram,
    optimized: &SpatialProgram,
    policy: SchedulePolicy,
    zero_mask: &[(RegionId, usize)],
) -> Result<Verdict, String> {
    prove_rewrite_equivalence_in(&Cache::standard(), baseline, optimized, policy, zero_mask)
}

/// [`prove_rewrite_equivalence`] using an explicit certificate cache (such as [`Cache::live`]).
pub fn prove_rewrite_equivalence_in(
    cache: &Cache,
    baseline: &SpatialProgram,
    optimized: &SpatialProgram,
    policy: SchedulePolicy,
    zero_mask: &[(RegionId, usize)],
) -> Result<Verdict, String> {
    compare(
        cache,
        "spatial_rewrite",
        (baseline, policy),
        (optimized, policy),
        zero_mask,
    )
}

/// Prove that every successful forward run admits its inverse and restores
/// the registers and the complete empty rings. A commit has no inverse.
pub fn prove_roundtrip_identity(
    program: &SpatialProgram,
    fwd_policy: SchedulePolicy,
    bwd_policy: SchedulePolicy,
    zero_mask: &[(RegionId, usize)],
) -> Result<Verdict, String> {
    prove_roundtrip_identity_in(
        &Cache::standard(),
        program,
        fwd_policy,
        bwd_policy,
        zero_mask,
    )
}

/// [`prove_roundtrip_identity`] using an explicit certificate cache (such as [`Cache::live`]).
pub fn prove_roundtrip_identity_in(
    cache: &Cache,
    program: &SpatialProgram,
    fwd_policy: SchedulePolicy,
    bwd_policy: SchedulePolicy,
    zero_mask: &[(RegionId, usize)],
) -> Result<Verdict, String> {
    let inverse = program.invert().map_err(|e| e.to_string())?;
    let Encoding {
        mut script,
        inputs,
        mut output,
    } = encode(program, fwd_policy)?;
    mask(&mut script, &inputs, zero_mask)?;
    script.assert_named("forward_runs", &output.no_trap());
    let premises = script.clone();
    let order = schedule(&inverse, bwd_policy).map_err(|e| e.to_string())?;
    output.run(&mut script, &inverse, bwd_policy, order)?;
    let claim = and(&[
        output.no_trap(),
        equal_words(&inputs, &output.registers),
        output.restored(),
    ]);
    prove(
        cache,
        "spatial_roundtrip",
        inputs,
        &premises,
        script,
        claim,
        |model| {
            replay::roundtrip(
                (program, fwd_policy),
                (&inverse, bwd_policy),
                model,
                zero_mask,
            )
        },
    )
}
