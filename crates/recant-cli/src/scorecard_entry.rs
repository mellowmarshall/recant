//! Top-level entry lift status for the scorecard (#52), and the whole-entry
//! profile of a read-only slice entry lifted at a stated capacity and run on
//! Baseline A's exact inputs (#704).

use crate::analyze;
use crate::args::RunOpts;
use crate::profile::Level;
use crate::scorecard::{BuildCtx, level_report, profitability_of};
use crate::scorecard_spec::{EntrySlice, WorkloadSpec, concise_reason};
use crate::scorecard_types::{BaselineRow, EntryProfile, EntryStatus, WholeBaselineCheck};
use recant_syntax::runs::Outcome;
use std::collections::BTreeSet;

/// Lift (and, for a slice entry, profile) `spec`'s top-level entry.
pub(crate) fn build_entry(
    spec: &WorkloadSpec,
    ctx: &BuildCtx<'_>,
    baselines: &[BaselineRow],
) -> Result<EntryStatus, String> {
    let name = spec.entry.display().to_string();
    let refused = |reason: String| EntryStatus {
        name: name.clone(),
        lifted: false,
        reason: Some(reason),
        whole: None,
    };
    let Some(sym) = spec.entry.resolve(ctx.ir_text) else {
        return Ok(refused(
            "symbol not emitted in no_std RV32IM IR".to_string(),
        ));
    };
    let Some(es) = &spec.entry_slice else {
        return Ok(match recant_lift::lift_gated(ctx.gated, &sym) {
            Ok(_) => EntryStatus {
                name: name.clone(),
                lifted: true,
                reason: None,
                whole: None,
            },
            Err(e) => refused(concise_reason(&e.to_string())),
        });
    };
    let cap = es.capacity();
    match recant_lift::lift_with_gated(ctx.gated, &sym, &[(es.param, cap)]) {
        Ok(lifted) => Ok(EntryStatus {
            name: name.clone(),
            lifted: true,
            reason: None,
            whole: Some(profile_whole(es, ctx, &sym, &name, &lifted, baselines)?),
        }),
        Err(e) => Ok(refused(format!(
            "at cap {cap}: {}",
            concise_reason(&e.to_string())
        ))),
    }
}

/// The start store of `lifted` for one input: its length, then the slice's
/// `capacity` words (one byte per word, unused tail words zero).
fn input_store(input: &[u8], capacity: u32) -> Vec<u32> {
    let mut store = Vec::with_capacity(1 + capacity as usize);
    store.push(input.len() as u32);
    store.extend(input.iter().map(|&b| u32::from(b)));
    store.resize(1 + capacity as usize, 0);
    store
}

/// The word at store index `at` of a finished run's printed `outcome`.
fn output_word(outcome: &str, at: usize) -> Option<u32> {
    match recant_syntax::runs::outcome(outcome).ok()? {
        Outcome::Ok(ws) => ws.get(at).copied(),
        Outcome::Stop(_) => None,
    }
}

/// Sum per-input levels into one; stopped if any input's run stopped.
fn sum_levels<'a>(levels: impl Iterator<Item = &'a Level>) -> Level {
    let mut out = Level::default();
    for l in levels {
        out.steps += l.steps;
        for (o, c) in out.classes.iter_mut().zip(l.classes) {
            *o += c;
        }
        for (op, cs) in &l.ops {
            let e = out.ops.entry(op.clone()).or_default();
            for (o, c) in e.iter_mut().zip(cs) {
                *o += c;
            }
        }
        if out.stopped.is_none() {
            out.stopped = l.stopped;
            out.outcome.clone_from(&l.outcome);
        }
    }
    out
}

/// Profile `lifted` on every Baseline A input of `es`, sum the counts, and
/// check PISA-T against each same-input Baseline A row.
fn profile_whole(
    es: &EntrySlice,
    ctx: &BuildCtx<'_>,
    sym: &str,
    name: &str,
    lifted: &recant_lift::Lifted,
    baselines: &[BaselineRow],
) -> Result<EntryProfile, String> {
    let cap = es.capacity();
    let mut rmir = Vec::new();
    let mut pisa = Vec::new();
    let mut sites = BTreeSet::new();
    if es.outputs.len() != es.inputs.len() {
        return Err(format!(
            "whole entry `{name}`: one expected output per input"
        ));
    }
    for (input, &want) in es.inputs.iter().zip(es.outputs) {
        let o = RunOpts {
            store: Some(input_store(input, cap)),
            ..ctx.run_opts.clone()
        };
        let (an, _) = analyze::analyze_lifted(ctx.ir_str, ctx.ir_text, sym, lifted, false, &o)
            .map_err(|e| {
                format!("analyze failed on whole entry `{name}` at cap {cap}: exit {e:?}")
            })?;
        if !an.profile.rmir.finished() || !an.profile.pisa.finished() {
            return Err(format!(
                "whole entry `{name}` at cap {cap} did not finish on a {}-byte input",
                input.len()
            ));
        }
        for (level, l) in [("R-MIR", &an.profile.rmir), ("PISA-T", &an.profile.pisa)] {
            let got = output_word(&l.outcome, lifted.outputs[0]);
            if got != Some(want) {
                return Err(format!(
                    "whole entry `{name}` at cap {cap}: {level} returned {got:x?} on a {}-byte input, not the native {want:#x}",
                    input.len()
                ));
            }
        }
        sites.extend(analyze::erasure_sites(&an).iter().map(|s| s.line));
        rmir.push(an.profile.rmir);
        pisa.push(an.profile.pisa);
    }
    let rmir = sum_levels(rmir.iter());
    let pisa = sum_levels(pisa.iter());
    let mut checks = Vec::with_capacity(es.whole_baseline_rows.len());
    for row_label in es.whole_baseline_rows {
        let row = baselines
            .iter()
            .find(|b| b.label == *row_label)
            .ok_or_else(|| format!("missing baseline row `{row_label}`"))?;
        checks.push(WholeBaselineCheck {
            baseline_label: row.label.clone(),
            n_cmos_whole: row.retired,
            pisa: profitability_of(&pisa, ctx.params, row.retired)?,
        });
    }
    Ok(EntryProfile {
        capacity: cap,
        input_lens: es.inputs.iter().map(|i| i.len()).collect(),
        erasure_sites: sites.len(),
        rmir: level_report(&rmir, ctx.params, None)?,
        pisa: level_report(&pisa, ctx.params, None)?,
        checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorecard_spec::{BASELINE_A_CRC32_INPUTS, BASELINE_A_CRC32_OUTPUTS, BEACHHEAD};

    #[test]
    fn crc32_entry_capacity_is_baseline_a_longest_input_and_inputs_match_firmware() {
        let firmware = include_str!("../../recant-baseline/firmware/src/suite/checksum.rs");
        assert!(
            firmware.contains(
                "pub const CRC32: [&[u8]; 2] = [b\"123456789\", b\"The quick brown fox jumps over the lazy dog\"];"
            ),
            "Baseline A crc32 inputs drifted from scorecard_spec::BASELINE_A_CRC32_INPUTS"
        );
        for (input, want) in BASELINE_A_CRC32_INPUTS.iter().zip(BASELINE_A_CRC32_OUTPUTS) {
            assert_eq!(recant_workloads::crc32::checksum(input), want);
        }
        assert_eq!(output_word("[1, 2, 3] m [4]", 3), Some(4));
        assert_eq!(output_word("stop SAssert", 0), None);
        let lens: Vec<usize> = BASELINE_A_CRC32_INPUTS.iter().map(|i| i.len()).collect();
        assert_eq!(lens, [9, 43]);
        let crc = BEACHHEAD.iter().find(|w| w.name == "crc32").expect("crc32");
        let es = crc.entry_slice.as_ref().expect("crc32 entry slice");
        assert_eq!(es.capacity(), 43);
        assert_eq!(es.param, "data.0");
        assert_eq!(es.outputs, BASELINE_A_CRC32_OUTPUTS);
        let slice_entries = BEACHHEAD.iter().filter(|w| w.entry_slice.is_some()).count();
        assert_eq!(slice_entries, 1);
        assert_eq!(
            input_store(b"123456789", 12),
            [9, 49, 50, 51, 52, 53, 54, 55, 56, 57, 0, 0, 0]
        );
    }
}
