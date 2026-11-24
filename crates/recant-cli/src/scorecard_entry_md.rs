//! Markdown and JSON rendering of top-level entry status and whole-entry
//! profiles (#704, #726) for [`crate::scorecard_md`].

use crate::profile::Class;
use crate::scorecard_md::{level_json, mult_at_eta, profitability_json, short_func, tier_text};
use crate::scorecard_types::{EntryProfile, EntryStatus, Scorecard};
use recant_syntax::render::string;

/// The Section 1 top-level lift status cell for `e`.
pub(crate) fn status_text(e: &EntryStatus) -> String {
    let f = short_func(&e.name);
    match (e.lifted, e.whole.as_ref().and_then(|w| w.capacity)) {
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
    match p.capacity {
        Some(cap) => format!("lifted at cap {cap}"),
        None => "lifted (fixed arrays)".to_string(),
    }
}

/// The parenthetical after an entry's name in the Section 2b check table.
fn entry_note(p: &EntryProfile) -> String {
    match p.capacity {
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
    o += "Each entry is lifted once and run on **every** Baseline A input of that workload, in order. A slice entry is lifted at the stated slice capacity `N` (the longest Baseline A input) and called once per input; a shorter input fills the slice with zero words past its length, which the program never reads. `sha256::compress` is lifted on its fixed arrays (`h`: 8 words, `block`: 64 bytes) and called once per FIPS 180-4 padded block of each message, chaining `h` from `H(0)`. `chacha20::block` is lifted on its fixed arrays (`key`: 32 bytes, `nonce`: 12 bytes; its two same-module calls inlined) and called once per 64-byte keystream block of the 114-byte message (counters 1 and 2). Counts are summed over all calls; every run (R-MIR and PISA-T) is checked to return the native result (for `compress`: R-MIR and PISA-T agree on `h` after each block, and each message ends at its FIPS 180-4 digest; for `block`: R-MIR and PISA-T return RFC 8439's keystream block, and the keystream XOR the message is RFC 8439 §2.4.2's ciphertext).\n\n";
    o += "In the second table, the first Baseline A row of an entry is the same workload on the same inputs: its `retired` count adds work the entry does not do (harness calls and result emission; for `sha256`, also `digest`'s padding, `Vec` and output around `compress`; for `chacha20`, also `encrypt`'s `Vec` and XOR around `block`), so it bounds the entry's own `N_CMOS` from above and its `M` is an upper bound, not the entry's own `M`. A later row (e.g. `crc32_table`) is a different, faster CMOS program of the same function on the same inputs: its `M` compares the entry against that faster program (also counting its harness work), not against the entry's own `N_CMOS`.\n\n";
    o += "| Workload | Entry | Lifted As | Baseline A Input Lengths (bytes) | Entry Calls | R-MIR Total (fwd/unc/mem/ctrl/burn) | PISA-T Total (fwd/unc/mem/ctrl/burn) | Erasure Sites |\n";
    o += "| --- | --- | --- | --- | ---: | --- | --- | ---: |\n";
    for (w, p) in &wholes {
        let lens: Vec<String> = p.input_lens.iter().map(usize::to_string).collect();
        let (rm, pi) = (&p.rmir, &p.pisa);
        o += &format!(
            "| {} | `{}` | {} | {} | {} | {} ({}/{}/{}/{}/{}) | {} ({}/{}/{}/{}/{}) | {} |\n",
            w.name,
            short_func(&w.entry.name),
            lifted_as(p),
            lens.join(" + "),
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
            "{{\"capacity\":{},\"input_lens\":[{}],\"calls\":{},\"erasure_sites\":{},\"rmir\":{},\"pisa\":{},\"whole_baseline_checks\":[{}]}}",
            p.capacity.map_or("null".to_string(), |c| c.to_string()),
            lens.join(","),
            p.calls,
            p.erasure_sites,
            level_json(&p.rmir),
            level_json(&p.pisa),
            checks.join(",")
        )
    });
    format!(
        "{{\"name\":{},\"lifted\":{},\"reason\":{reason},\"whole\":{whole}}}",
        string(&e.name),
        e.lifted
    )
}
