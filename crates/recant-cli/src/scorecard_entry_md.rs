//! Markdown and JSON rendering of top-level entry status and whole-entry
//! profiles (#704) for [`crate::scorecard_md`].

use crate::profile::Class;
use crate::scorecard_md::{level_json, mult_at_eta, profitability_json, short_func, tier_text};
use crate::scorecard_types::{EntryStatus, Scorecard};
use recant_syntax::render::string;

/// The Section 1 top-level lift status cell for `e`.
pub(crate) fn status_text(e: &EntryStatus) -> String {
    let f = short_func(&e.name);
    match (e.lifted, &e.whole) {
        (true, Some(w)) => format!("lifted at cap {} (`{f}`)", w.capacity),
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

/// Section 2b: whole entries lifted at a slice capacity and profiled on
/// Baseline A's exact inputs; empty when there are none.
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
    o += "\n### 2b. Whole-Entry Profiles at Baseline A Inputs (Slice Capacity)\n\n";
    o += "Each entry is lifted once at the stated slice capacity `N` (the longest Baseline A input, so no input is truncated or padded past its length) and run on **every** Baseline A input of that workload, in order; counts are summed over those inputs. Baseline A's `retired` count covers the same inputs plus harness work (calls, result emission), so it is an upper bound on the entry's true `N_CMOS` and the `M` below is an upper bound too.\n\n";
    o += "| Workload | Entry | Capacity | Baseline A Input Lengths (bytes) | R-MIR Total (fwd/unc/mem/ctrl/burn) | PISA-T Total (fwd/unc/mem/ctrl/burn) | Erasure Sites |\n";
    o += "| --- | --- | ---: | --- | --- | --- | ---: |\n";
    for (w, p) in &wholes {
        let lens: Vec<String> = p.input_lens.iter().map(usize::to_string).collect();
        let (rm, pi) = (&p.rmir, &p.pisa);
        o += &format!(
            "| {} | `{}` | lifted at cap {} | {} | {} ({}/{}/{}/{}/{}) | {} ({}/{}/{}/{}/{}) | {} |\n",
            w.name,
            short_func(&w.entry.name),
            p.capacity,
            lens.join(" + "),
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
        "\n| Entry | Baseline A Row (same inputs) | Whole-Workload `N_CMOS` | PISA-T Tier (vs whole) | PISA-T `M` (@{hi_eta}) | PISA-T `eta*` (all / data) |\n"
    );
    o += "| --- | --- | ---: | --- | --- | --- |\n";
    for (w, p) in &wholes {
        for chk in &p.checks {
            o += &format!(
                "| `{}` (cap {}) | `{}` | {} | {} | {} | {} / {} |\n",
                short_func(&w.entry.name),
                p.capacity,
                chk.baseline_label,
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
                    "{{\"baseline_label\":{},\"n_cmos_whole\":{},\"pisa\":{}}}",
                    string(&c.baseline_label),
                    c.n_cmos_whole,
                    profitability_json(&c.pisa)
                )
            })
            .collect();
        format!(
            "{{\"capacity\":{},\"input_lens\":[{}],\"erasure_sites\":{},\"rmir\":{},\"pisa\":{},\"whole_baseline_checks\":[{}]}}",
            p.capacity,
            lens.join(","),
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
