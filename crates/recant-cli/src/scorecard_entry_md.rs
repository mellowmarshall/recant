//! Markdown and JSON rendering of top-level entry status and whole-entry
//! profiles (#704, #726, #781, #962) for [`crate::scorecard_md`].

use crate::profile::Class;
use crate::scorecard_md::{level_json, mult_at_eta, profitability_json, short_func, tier_text};
use crate::scorecard_types::{EntryProfile, EntryShape, EntryStatus, Scorecard};
use recant_syntax::render::string;

/// The Section 1 top-level lift status cell for `e`.
pub(crate) fn status_text(e: &EntryStatus) -> String {
    let f = short_func(&e.name);
    match (e.lifted, e.whole.as_ref().and_then(EntryProfile::capacity)) {
        (true, Some(cap)) => format!("lifted at cap {cap} (`{f}`)"),
        (true, None) => format!("lifted (`{f}`)"),
        (false, _) => format!(
            "refused (`{f}`): {}",
            e.reason.as_deref().unwrap_or("unsupported")
        ),
    }
}

/// The Section 4 whole-entry coverage line.
pub(crate) fn coverage_line(sc: &Scorecard) -> String {
    let lifted: Vec<String> = sc
        .workloads
        .iter()
        .filter(|w| w.entry.lifted)
        .map(|w| status_text(&w.entry))
        .collect();
    format!(
        "- **Whole-entry coverage**: {}/{} beachhead top-level entries lift on RV32IM ({}).\n",
        lifted.len(),
        sc.workloads.len(),
        if lifted.is_empty() {
            "none".to_string()
        } else {
            lifted.join(", ")
        }
    )
}

/// How `p`'s entry was lifted, for the Section 2b profile table.
fn lifted_as(p: &EntryProfile) -> String {
    match p.shape {
        EntryShape::Slice { capacity } => format!("lifted at cap {capacity}"),
        EntryShape::FixedArrays => "lifted (fixed arrays)".to_string(),
        EntryShape::FixedStruct => "lifted (fixed struct)".to_string(),
    }
}

/// The Baseline A inputs cell of `p`: each input's byte length, or the
/// samples of its closed loop.
fn inputs_cell(p: &EntryProfile) -> String {
    match p.samples {
        Some(n) => format!("{n} samples"),
        None => {
            let lens: Vec<String> = p.input_lens.iter().map(usize::to_string).collect();
            lens.join(" + ")
        }
    }
}

/// The parenthetical after an entry's name in the Section 2b check table.
fn entry_note(p: &EntryProfile) -> String {
    match p.capacity() {
        Some(cap) => format!("cap {cap}"),
        None => format!("{} calls", p.calls),
    }
}

/// Section 2b: whole entries profiled on Baseline A's exact inputs; empty
/// when there are none.
pub(crate) fn whole_section(sc: &Scorecard, hi_eta: f64) -> String {
    let wholes: Vec<_> = sc
        .workloads
        .iter()
        .filter_map(|w| w.entry.whole.as_ref().map(|p| (w, p)))
        .collect();
    if wholes.is_empty() {
        return String::new();
    }
    let mut o = String::new();
    o += "\n### 2b. Whole-Entry Profiles at Baseline A Inputs\n\n";
    o += "Each entry is lifted once and run on **every** Baseline A input of that workload, in order. A slice entry is lifted at the stated slice capacity `N` (the longest Baseline A input) and called once per input; a shorter input fills the slice with zero words past its length, which the program never reads. `sha256::compress` is lifted on its fixed arrays (`h`: 8 words, `block`: 64 bytes) and called once per FIPS 180-4 padded block of each message, chaining `h` from `H(0)`. `chacha20::block` is lifted on its fixed arrays (`key`: 32 bytes, `nonce`: 12 bytes; its two same-module calls inlined) and called once per 64-byte keystream block of the 114-byte message (counters 1 and 2). `pid::PidQ15::step` is lifted on its fixed struct (`&mut PidQ15`: one 16-bit data-memory slot per 2 bytes, one word per field, the `i64` integrator as two 32-bit words) and called once per sample of the 32-sample closed loop, chaining the controller state from each call into the next; the plant runs natively between calls, as in the firmware. `poly1305::mac` is lifted with its message slice at capacity 34 (RFC 8439 §2.5.2's 34-byte message: three iterations of the block loop, the last a 2-byte block; `limbs` and `mul_mod` inlined) beside its fixed `key` array (32 bytes) and called once. `aes128::encrypt_block` is lifted on its fixed arrays (`key`: 16 bytes as four words, `plaintext`: 16 bytes; `expand_key` and its ten `round`s inlined, each of its 200 S-boxes a call of one `sbox` procedure) and called once on FIPS-197 Appendix C.1's block. D4 runs all three lifting passes on the 64-sample Baseline A signal and writes interleaved approximation and detail coefficients. `fir::filter_into` is lifted with its slices at capacities 16 (`taps`) and 64 (`x`, `y`), its sample loop kept as one R-MIR loop that stores each output through a history region (#2039), and called once on the 16 Baseline A taps and the 64-sample signal. `iir::CascadeQ14::push` is lifted on its `&mut CascadeQ14` struct with its two `Vec` field slices (`sections` and `state`) at capacity 2 sections (#1825, #2225) and called once per sample of the 64-sample Baseline A signal, chaining the 2-section state from rest across all calls. `xcorr::direct_into` is lifted with its slices at capacities 32 (`x`), 16 (`y`), and 47 (`out`, 94 32-bit words), its lag loop kept as one R-MIR loop that stores each `i64` output pair through a history region (#2223), and called once on the 32-sample Baseline A signal and 16-sample template. Counts are summed over all calls; every run (R-MIR and PISA-T) is checked to return the native result (for `compress`: R-MIR and PISA-T agree on `h` after each block, and each message ends at its FIPS 180-4 digest; for `block`: R-MIR and PISA-T return RFC 8439's keystream block, and the keystream XOR the message is RFC 8439 §2.4.2's ciphertext; for `step`: R-MIR and PISA-T agree on `u[n]` and the whole state after each sample, `u[n]` is the native output, the gains and limits are unchanged, `prev_meas` holds `y[n]`, and the run ends at the native integrator; for `mac`: R-MIR and PISA-T return RFC 8439 §2.5.2's tag; for `encrypt_block`: R-MIR and PISA-T return FIPS-197 Appendix C.1's ciphertext; for `filter_into`: R-MIR and PISA-T write the Baseline A filter's 64 outputs into `y`; for `CascadeQ14::push`: R-MIR and PISA-T agree on each output and chained state across all 64 samples, keeping the header and sections unchanged and matching Baseline A `iir`; for `direct_into`: R-MIR and PISA-T write the Baseline A cross-correlation's 47 `i64` lags into `out`). PISA-T is compiled under each entry's verified entry contract (every non-argument variable 0, each argument below `2^width`, each slice length below the power of two above its capacity); every call's start store is checked to meet it, a slice input past its capacity is refused, and PISA-T runs forward only. The Baseline A Inputs column gives each input's length in bytes or samples.\n\n";
    o += "The second table compares PISA-T against measured Baseline A counts on the same inputs. The Reads As column identifies the work included in each CMOS count. A row that includes the same entry algorithm plus harness and output work gives an upper bound on its CMOS instruction count. The allocating D4 row and the table-driven CRC32 row give measured comparisons against other implementations.\n\n";
    o += "| Workload | Entry | Lifted As | Baseline A Inputs | Entry Calls | R-MIR Total (fwd/unc/mem/ctrl/burn) | PISA-T Total (fwd/unc/mem/ctrl/burn) | Erasure Sites |\n";
    o += "| --- | --- | --- | --- | ---: | --- | --- | ---: |\n";
    for (w, p) in &wholes {
        let (rm, pi) = (&p.rmir, &p.pisa);
        o += &format!(
            "| {} | `{}` | {} | {} | {} | {} ({}/{}/{}/{}/{}) | {} ({}/{}/{}/{}/{}) | {} |\n",
            w.name,
            short_func(&w.entry.name),
            lifted_as(p),
            inputs_cell(p),
            p.calls,
            rm.steps,
            rm.count(Class::Forward),
            rm.count(Class::Uncompute),
            rm.count(Class::Memory),
            rm.count(Class::Control),
            rm.count(Class::Burn),
            pi.steps,
            pi.count(Class::Forward),
            pi.count(Class::Uncompute),
            pi.count(Class::Memory),
            pi.count(Class::Control),
            pi.count(Class::Burn),
            p.erasure_sites,
        );
    }
    o += &format!(
        "\n| Entry | Baseline A Row (same inputs) | Reads As | Whole-Workload `N_CMOS` | PISA-T Tier (vs whole) | PISA-T `M` (@{hi_eta}) | PISA-T `eta*` (all / data) |\n"
    );
    o += "| --- | --- | --- | ---: | --- | --- | --- |\n";
    for (w, p) in &wholes {
        for c in &p.checks {
            let chk = &c.check;
            o += &format!(
                "| `{}` ({}) | `{}` | {} | {} | {} | {} | {} / {} |\n",
                short_func(&w.entry.name),
                entry_note(p),
                chk.baseline_label,
                c.reads_as,
                chk.n_cmos_whole,
                tier_text(chk.pisa.tier),
                mult_at_eta(&chk.pisa, hi_eta),
                chk.pisa.breakeven.range_text(),
                chk.pisa.breakeven.data_only_text(),
            );
        }
    }
    o
}

/// The JSON `entry` object for `e`.
pub(crate) fn entry_json(e: &EntryStatus) -> String {
    let reason = e.reason.as_deref().map_or("null".to_string(), string);
    let whole = e.whole.as_ref().map_or("null".to_string(), |p| {
        let lens: Vec<String> = p.input_lens.iter().map(usize::to_string).collect();
        let checks: Vec<String> = p
            .checks
            .iter()
            .map(|c| {
                format!(
                    "{{\"baseline_label\":{},\"reads_as\":{},\"n_cmos_whole\":{},\"pisa\":{}}}",
                    string(&c.check.baseline_label),
                    string(&c.reads_as),
                    c.check.n_cmos_whole,
                    profitability_json(&c.check.pisa)
                )
            })
            .collect();
        format!(
            "{{\"capacity\":{},\"input_lens\":[{}],\"calls\":{},\"erasure_sites\":{},\"rmir\":{},\"pisa\":{},\"whole_baseline_checks\":[{}],\"shape\":\"{}\",\"samples\":{}}}",
            p.capacity().map_or("null".to_string(), |c| c.to_string()),
            lens.join(","),
            p.calls,
            p.erasure_sites,
            level_json(&p.rmir),
            level_json(&p.pisa),
            checks.join(","),
            p.shape.name(),
            p.samples.map_or("null".to_string(), |n| n.to_string())
        )
    });
    format!(
        "{{\"name\":{},\"lifted\":{},\"reason\":{reason},\"whole\":{whole}}}",
        string(&e.name),
        e.lifted
    )
}
