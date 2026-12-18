//! Top-level entry lift status for the scorecard (#52), and the whole-entry
//! profile on Baseline A's exact inputs of a read-only slice entry lifted at
//! a stated capacity (#704), of `sha256::compress` on its fixed arrays,
//! one call per padded block (#726), of `chacha20::block`, one call per
//! keystream block (`crate::scorecard_entry_chacha`, #766), and of
//! `pid::PidQ15::step`, one call per closed-loop sample
//! (`crate::scorecard_entry_pid`, #781), and of `poly1305::mac`, its
//! message slice at capacity 34 (`crate::scorecard_entry_poly`, #962), and
//! of `aes128::encrypt_block`, one call (`crate::scorecard_entry_aes`,
//! #1025). All calls of one entry share one [`LiftedSession`].

use crate::analyze::{self, Analysis};
use crate::analyze_lifted::LiftedSession;
use crate::args::RunOpts;
use crate::profile::Level;
use crate::scorecard::{BuildCtx, level_report, profitability_of};
use crate::scorecard_spec::{
    EntryBaselineRow, EntryProfileSpec, EntrySlice, Sha256Blocks, WorkloadSpec, concise_reason,
};
use crate::scorecard_types::{
    BaselineRow, EntryBaselineCheck, EntryProfile, EntryShape, EntryStatus, WholeBaselineCheck,
};
use recant_ast::runs::Outcome;
use std::collections::BTreeSet;

/// FIPS 180-4's initial hash value `H(0)`.
const SHA256_H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// Lift (and, with an entry profile, profile) `spec`'s top-level entry.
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
    let lifted = |whole: Option<EntryProfile>| EntryStatus {
        name: name.clone(),
        lifted: true,
        reason: None,
        whole,
    };
    let Some(sym) = spec.entry.resolve(ctx.ir_text) else {
        return Ok(refused(
            "symbol not emitted in no_std RV32IM IR".to_string(),
        ));
    };
    let Some(check) = &spec.entry_profile else {
        return Ok(match recant_lift::lift_gated(ctx.gated, &sym) {
            Ok(_) => lifted(None),
            Err(e) => refused(concise_reason(&e.to_string())),
        });
    };
    let call = |l| Call {
        ctx,
        sym: &sym,
        name: &name,
        lifted: l,
        session: None,
    };
    let refuse = |e: recant_lift::Error| Ok(refused(concise_reason(&e.to_string())));
    let totals = match &check.profile {
        EntryProfileSpec::Slice(es) => {
            let cap = es.capacity();
            match recant_lift::lift_with_gated(ctx.gated, &sym, &[(es.param, cap)]) {
                Ok(l) => profile_slice(es, &mut call(&l))?,
                Err(e) => {
                    return Ok(refused(format!(
                        "at cap {cap}: {}",
                        concise_reason(&e.to_string())
                    )));
                }
            }
        }
        EntryProfileSpec::Sha256Blocks(sb) => match recant_lift::lift_gated(ctx.gated, &sym) {
            Ok(l) => profile_sha256(sb, &mut call(&l))?,
            Err(e) => return refuse(e),
        },
        EntryProfileSpec::Chacha20Blocks(cb) => match recant_lift::lift_gated(ctx.gated, &sym) {
            Ok(l) => crate::scorecard_entry_chacha::profile_chacha20(cb, &mut call(&l))?,
            Err(e) => return refuse(e),
        },
        EntryProfileSpec::PidClosedLoop(pc) => match recant_lift::lift_gated(ctx.gated, &sym) {
            Ok(l) => crate::scorecard_entry_pid::profile_pid(pc, &mut call(&l))?,
            Err(e) => return refuse(e),
        },
        EntryProfileSpec::Aes128Block(ab) => match recant_lift::lift_gated(ctx.gated, &sym) {
            Ok(l) => crate::scorecard_entry_aes::profile_aes128(ab, &mut call(&l))?,
            Err(e) => return refuse(e),
        },
        EntryProfileSpec::Poly1305Mac(pm) => {
            match recant_lift::lift_with_gated(ctx.gated, &sym, &pm.slices()) {
                Ok(l) => crate::scorecard_entry_poly::profile_poly1305(pm, &mut call(&l))?,
                Err(e) => return refuse(e),
            }
        }
        EntryProfileSpec::WaveletD4 => {
            use crate::scorecard_entry_wavelet::{SLICES, profile_wavelet};
            match recant_lift::lift_with_gated(ctx.gated, &sym, &SLICES) {
                Ok(l) => profile_wavelet(&mut call(&l))?,
                Err(e) => return refuse(e),
            }
        }
        EntryProfileSpec::FirFilter => {
            use crate::scorecard_entry_fir::{SLICES, profile_fir};
            match recant_lift::lift_with_gated(ctx.gated, &sym, &SLICES) {
                Ok(l) => profile_fir(&mut call(&l))?,
                Err(e) => return refuse(e),
            }
        }
        EntryProfileSpec::IirCascade => {
            use crate::scorecard_entry_iir::{discover_layout, profile_iir};
            let layout = discover_layout(ctx.ir_text, &sym)?;
            let slices = layout.slices();
            match recant_lift::lift_with_gated(ctx.gated, &sym, &slices) {
                Ok(l) => profile_iir(&layout, &mut call(&l))?,
                Err(e) => return refuse(e),
            }
        }
        EntryProfileSpec::XcorrDirect => {
            use crate::scorecard_entry_xcorr::{SLICES, profile_xcorr};
            match recant_lift::lift_with_gated(ctx.gated, &sym, &SLICES) {
                Ok(l) => profile_xcorr(&mut call(&l))?,
                Err(e) => return refuse(e),
            }
        }
    };
    Ok(lifted(Some(totals.finish(
        ctx,
        check.baseline_rows,
        baselines,
    )?)))
}

/// One whole entry to call: its symbol, display name and lift in `ctx`,
/// and the session its calls share (opened by the first call).
pub(crate) struct Call<'a> {
    ctx: &'a BuildCtx<'a>,
    sym: &'a str,
    pub(crate) name: &'a str,
    pub(crate) lifted: &'a recant_lift::Lifted,
    session: Option<LiftedSession<'a>>,
}

impl Call<'_> {
    /// Analyze the entry from `store`, which must finish on R-MIR and
    /// PISA-T; `what` names the call in errors.
    pub(crate) fn run(&mut self, store: Vec<u32>, what: &str) -> Result<Analysis, String> {
        let name = self.name;
        let failed = |e: crate::exit::Exit| {
            format!("analyze failed on whole entry `{name}` {what}: exit {e:?}")
        };
        let o = RunOpts {
            store: Some(store),
            ..self.ctx.run_opts.clone()
        };
        let session = match &mut self.session {
            Some(s) => s,
            None => {
                let (c, l) = (self.ctx, self.lifted);
                let k = crate::profile_lifted::entry_contract(l).map_err(failed)?;
                let s = LiftedSession::new(c.ir_str, c.ir_text, self.sym, l, false, k);
                self.session.insert(s.map_err(failed)?)
            }
        };
        let (an, _) = session.run(&o).map_err(failed)?;
        if !an.profile.rmir.finished() || !an.profile.pisa.finished() {
            return Err(format!("whole entry `{name}` did not finish {what}"));
        }
        Ok(an)
    }
}

/// Per-call levels and erasure sites, summed into an [`EntryProfile`].
pub(crate) struct Totals {
    shape: EntryShape,
    input_lens: Vec<usize>,
    samples: Option<usize>,
    rmir: Vec<Level>,
    pisa: Vec<Level>,
    sites: BTreeSet<u32>,
}

impl Totals {
    pub(crate) fn new(shape: EntryShape, input_lens: Vec<usize>, samples: Option<usize>) -> Self {
        Self {
            shape,
            input_lens,
            samples,
            rmir: Vec::new(),
            pisa: Vec::new(),
            sites: BTreeSet::new(),
        }
    }

    pub(crate) fn add(&mut self, an: Analysis) {
        self.sites
            .extend(analyze::erasure_sites(&an).iter().map(|s| s.line));
        self.rmir.push(an.profile.rmir);
        self.pisa.push(an.profile.pisa);
    }

    /// The summed profile, with PISA-T checked against each same-input
    /// Baseline A row of `rows`.
    fn finish(
        self,
        ctx: &BuildCtx<'_>,
        rows: &[EntryBaselineRow],
        baselines: &[BaselineRow],
    ) -> Result<EntryProfile, String> {
        let rmir = sum_levels(self.rmir.iter());
        let pisa = sum_levels(self.pisa.iter());
        let mut checks = Vec::with_capacity(rows.len());
        for r in rows {
            let row = baselines
                .iter()
                .find(|b| b.label == r.row)
                .ok_or_else(|| format!("missing baseline row `{}`", r.row))?;
            checks.push(EntryBaselineCheck {
                reads_as: r.reads_as.to_string(),
                check: WholeBaselineCheck {
                    baseline_label: row.label.clone(),
                    n_cmos_whole: row.retired,
                    pisa: profitability_of(&pisa, ctx.params, row.retired)?,
                },
            });
        }
        Ok(EntryProfile {
            shape: self.shape,
            input_lens: self.input_lens,
            samples: self.samples,
            calls: self.rmir.len(),
            erasure_sites: self.sites.len(),
            rmir: level_report(&rmir, ctx.params, None)?,
            pisa: level_report(&pisa, ctx.params, None)?,
            checks,
        })
    }
}

/// The start store of `lifted` for one input: its length, then the slice's
/// `capacity` words (one byte per word, unused tail words zero); `None`
/// for an input past `capacity`. The entry contract only holds the
/// length below a power of two, so this keeps the lift's precondition
/// `len <= capacity` on every call.
fn input_store(input: &[u8], capacity: u32) -> Option<Vec<u32>> {
    if input.len() > capacity as usize {
        return None;
    }
    let mut store = Vec::with_capacity(1 + capacity as usize);
    store.push(input.len() as u32);
    store.extend(input.iter().map(|&b| u32::from(b)));
    store.resize(1 + capacity as usize, 0);
    Some(store)
}

/// The words of a finished run's printed `outcome` (variables, then data
/// memory); `None` when it stopped.
pub(crate) fn outcome_words(outcome: &str) -> Option<Vec<u32>> {
    match recant_ast::runs::outcome(outcome).ok()? {
        Outcome::Ok(ws) => Some(ws),
        Outcome::Stop(_) => None,
    }
}

/// Sum per-call levels into one; stopped if any call's run stopped.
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

/// Profile `lifted` on every Baseline A input of `es`, one call each.
fn profile_slice(es: &EntrySlice, call: &mut Call<'_>) -> Result<Totals, String> {
    let (cap, name, lifted) = (es.capacity(), call.name, call.lifted);
    if es.outputs.len() != es.inputs.len() {
        return Err(format!(
            "whole entry `{name}`: one expected output per input"
        ));
    }
    let lens = es.inputs.iter().map(|i| i.len()).collect();
    let mut totals = Totals::new(EntryShape::Slice { capacity: cap }, lens, None);
    for (input, &want) in es.inputs.iter().zip(es.outputs) {
        let what = format!("at cap {cap} on a {}-byte input", input.len());
        let store = input_store(input, cap)
            .ok_or_else(|| format!("whole entry `{name}` {what}: past its capacity"))?;
        let an = call.run(store, &what)?;
        for (level, l) in [("R-MIR", &an.profile.rmir), ("PISA-T", &an.profile.pisa)] {
            let got = outcome_words(&l.outcome).and_then(|ws| ws.get(lifted.outputs[0]).copied());
            if got != Some(want) {
                return Err(format!(
                    "whole entry `{name}` {what}: {level} returned {got:x?}, not the native {want:#x}"
                ));
            }
        }
        totals.add(an);
    }
    Ok(totals)
}

/// SHA-256's padding (FIPS 180-4 §5.1.1): the message, a 1 bit, zeros, and
/// its length in bits, as 64-byte blocks.
fn padded(msg: &[u8]) -> Vec<[u8; 64]> {
    let mut m = msg.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&(8 * msg.len() as u64).to_be_bytes());
    m.chunks(64)
        .map(|c| c.try_into().expect("64-byte chunk"))
        .collect()
}

/// Profile `compress` on every padded block of each Baseline A message of
/// `sb`, chaining `h` from `H(0)`: R-MIR and PISA-T must agree on `h` after
/// each block, and end each message at its FIPS 180-4 digest.
fn profile_sha256(sb: &Sha256Blocks, call: &mut Call<'_>) -> Result<Totals, String> {
    let (name, lifted) = (call.name, call.lifted);
    let w = lifted
        .memory
        .as_ref()
        .ok_or_else(|| format!("whole entry `{name}`: no wrapped data memory"))?;
    let params: Vec<(&str, u32, u32)> = w
        .memory
        .arrays
        .iter()
        .filter(|a| a.init.is_none())
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    if params != [("h", 32, 32), ("block", 64, 32)] {
        return Err(format!(
            "whole entry `{name}`: parameter arrays {params:?}, not `h` (8 words) then `block` (16 words)"
        ));
    }
    if sb.digests.len() != sb.messages.len() {
        return Err(format!(
            "whole entry `{name}`: one expected digest per message"
        ));
    }
    let h_at = w.module.vars.len() + w.memory.arrays[0].base as usize;
    let lens = sb.messages.iter().map(|m| m.len()).collect();
    let mut totals = Totals::new(EntryShape::FixedArrays, lens, None);
    for (msg, want) in sb.messages.iter().zip(sb.digests) {
        let mut h = SHA256_H0;
        for (k, block) in padded(msg).iter().enumerate() {
            let what = format!("on block {k} of a {}-byte message", msg.len());
            let mut store = h.to_vec();
            store.extend(
                block
                    .chunks(4)
                    .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes"))),
            );
            let an = call.run(store, &what)?;
            let state = |l: &Level| -> Option<[u32; 8]> {
                outcome_words(&l.outcome)?
                    .get(h_at..h_at + 8)?
                    .try_into()
                    .ok()
            };
            let (rmir, pisa) = (state(&an.profile.rmir), state(&an.profile.pisa));
            h = match (rmir, pisa) {
                (Some(r), Some(p)) if r == p => r,
                _ => {
                    return Err(format!(
                        "whole entry `{name}` {what}: R-MIR `h` {rmir:x?} and PISA-T `h` {pisa:x?} differ"
                    ));
                }
            };
            totals.add(an);
        }
        if h != *want {
            return Err(format!(
                "whole entry `{name}`: a {}-byte message ends at {h:x?}, not the FIPS 180-4 {want:x?}",
                msg.len()
            ));
        }
    }
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorecard_spec::{
        BASELINE_A_CRC32_INPUTS, BASELINE_A_CRC32_OUTPUTS, BASELINE_A_SHA256_DIGESTS,
        BASELINE_A_SHA256_MESSAGES, BEACHHEAD,
    };

    fn profile_of(name: &str) -> &'static EntryProfileSpec {
        let w = BEACHHEAD.iter().find(|w| w.name == name).expect(name);
        &w.entry_profile.as_ref().expect("entry profile").profile
    }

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
        assert_eq!(outcome_words("[1, 2, 3] m [4]"), Some(vec![1, 2, 3, 4]));
        assert_eq!(outcome_words("stop SAssert"), None);
        let lens: Vec<usize> = BASELINE_A_CRC32_INPUTS.iter().map(|i| i.len()).collect();
        assert_eq!(lens, [9, 43]);
        let EntryProfileSpec::Slice(es) = profile_of("crc32") else {
            panic!("crc32 is a slice entry");
        };
        assert_eq!(es.capacity(), 43);
        assert_eq!(es.param, "data.0");
        assert_eq!(es.outputs, BASELINE_A_CRC32_OUTPUTS);
        let profiled = BEACHHEAD
            .iter()
            .filter(|w| w.entry_profile.is_some())
            .count();
        assert_eq!(profiled, 10);
        assert_eq!(
            input_store(b"123456789", 12).expect("within capacity"),
            [9, 49, 50, 51, 52, 53, 54, 55, 56, 57, 0, 0, 0]
        );
        // the length 9 meets a cap-8 contract (below 16): refused here
        assert_eq!(input_store(b"123456789", 8), None);
        assert_eq!(input_store(b"123456789", 9).map(|s| s.len()), Some(10));
    }

    #[test]
    fn sha256_entry_messages_match_firmware_and_digests_are_fips_180_4() {
        let firmware = include_str!("../../recant-baseline/firmware/src/suite/crypto.rs");
        assert!(
            firmware.contains(
                "pub const SHA256: [&[u8]; 2] = [\n    b\"abc\",\n    b\"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq\",\n];"
            ),
            "Baseline A sha256 messages drifted from scorecard_spec::BASELINE_A_SHA256_MESSAGES"
        );
        for (msg, want) in BASELINE_A_SHA256_MESSAGES
            .iter()
            .zip(BASELINE_A_SHA256_DIGESTS)
        {
            let bytes: Vec<u8> = want.iter().flat_map(|w| w.to_be_bytes()).collect();
            assert_eq!(recant_workloads::sha256::digest(msg), bytes[..]);
            let mut h = SHA256_H0;
            for block in padded(msg) {
                recant_workloads::sha256::compress(&mut h, &block);
            }
            assert_eq!(h, want);
        }
        let blocks: Vec<usize> = BASELINE_A_SHA256_MESSAGES
            .iter()
            .map(|m| padded(m).len())
            .collect();
        assert_eq!(blocks, [1, 2]);
        let abc = padded(b"abc");
        assert_eq!(abc[0][..4], [b'a', b'b', b'c', 0x80]);
        assert_eq!(abc[0][63], 24);
        let EntryProfileSpec::Sha256Blocks(sb) = profile_of("sha256") else {
            panic!("sha256 is a block entry");
        };
        assert_eq!(sb.messages, BASELINE_A_SHA256_MESSAGES);
        assert_eq!(sb.digests, BASELINE_A_SHA256_DIGESTS);
    }
}
