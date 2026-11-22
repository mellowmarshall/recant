//! Markdown and JSON renderers for the scorecard's certified `--opt`
//! figures (#714, `crate::scorecard_opt`). Without `--opt` every function
//! here renders nothing, so the scorecard's output is unchanged.

use crate::profile_opt::Proof;
use crate::scorecard_md::{level_json, short_func};
use crate::scorecard_opt::{KernelOpt, reduction_pct};
use crate::scorecard_types::{KernelReport, Scorecard};
use recant_syntax::render::string;

/// The verdict as the Markdown table names it.
fn verdict_text(p: &Proof) -> String {
    match p {
        Proof::Proved { .. } => "proved".to_string(),
        Proof::Unproved(_) => "NOT certified (no Z3): omitted".to_string(),
        Proof::Refused(_) => "refused (not proved): omitted".to_string(),
        Proof::Unchanged => "unchanged (no rewrite kept)".to_string(),
    }
}

/// One Markdown row of kernel `k` with its `--opt` result `o`.
fn row(k: &KernelReport, o: &KernelOpt) -> String {
    let kind = if k.memory_backed { "memory" } else { "scalar" };
    let (rlimit, rmir, pisa, delta, sites) = match o.certified() {
        Some(c) => (
            c.rlimit.to_string(),
            format!("{} → {}", k.rmir.steps, c.rmir.steps),
            format!("{} → {}", k.pisa.steps, c.pisa.steps),
            format!("{:.1}%", reduction_pct(k.pisa.steps, c.pisa.steps)),
            c.erasure_sites.to_string(),
        ),
        None => (
            "—".to_string(),
            format!("{} → —", k.rmir.steps),
            format!("{} → —", k.pisa.steps),
            "—".to_string(),
            "—".to_string(),
        ),
    };
    format!(
        "| {} | `{}` | {kind} | {} | {rlimit} | {rmir} | {pisa} | {delta} | {sites} |\n",
        k.workload,
        short_func(&k.func),
        verdict_text(o.proof()),
    )
}

/// The Markdown section of certified `--opt` figures; empty without `--opt`.
pub(crate) fn section(sc: &Scorecard) -> String {
    if !sc.opt {
        return String::new();
    }
    let rows: Vec<(&KernelReport, &KernelOpt)> = sc
        .workloads
        .iter()
        .flat_map(|w| &w.kernels)
        .filter_map(|k| k.opt.as_ref().map(|o| (k, o)))
        .collect();
    let proved = |memory: bool| {
        rows.iter()
            .filter(|(k, o)| k.memory_backed == memory && o.certified().is_some())
            .count()
    };
    let (scalar, memory) = (proved(false), proved(true));
    let mut o = String::new();
    o += "\n### 2c. Certified `--opt` Step Counts (Z3-proved only)\n\n";
    o += "Each kernel is optimized under the lifter's entry contract (the wrapped program's own contract for data memory) and proved equal to the lifted function by its `lift` / `lift-mem-opt` certificate with the pinned Z3. An optimized figure is shown **only** when Z3 proves it; `refused`, `unchanged` and NOT certified (no Z3) kernels show `—` and keep their lifted figures above. `rlimit` is the most one solver check spent (0: the answer was kept in the certificate cache). An optimized run has no compute/uncompute halves (`u = 0`).\n\n";
    o += &format!(
        "- **Proved**: {} of {} kernels ({scalar} scalar + {memory} memory).\n\n",
        scalar + memory,
        rows.len()
    );
    o += "| Workload | Kernel | Kind | `--opt` Verdict | rlimit | R-MIR Steps (lifted → opt) | PISA-T Steps (lifted → opt) | PISA-T Reduction | Erasure Sites (opt) |\n";
    o += "| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |\n";
    for (k, opt) in &rows {
        o += &row(k, opt);
    }
    o
}

/// The JSON value of `o`: `{"proof", "rlimit", "why", "certified"}`, with
/// `certified` (`{"rmir", "pisa", "erasure_sites", "pisa_reduction_pct"}`)
/// `null` unless the verdict is proved.
fn opt_json(k: &KernelReport, o: &KernelOpt) -> String {
    let (rlimit, why) = match o.proof() {
        Proof::Proved { rlimit } => (rlimit.to_string(), "null".to_string()),
        Proof::Unproved(w) | Proof::Refused(w) => ("null".to_string(), string(w)),
        Proof::Unchanged => ("null".to_string(), "null".to_string()),
    };
    let certified = o.certified().map_or("null".to_string(), |c| {
        format!(
            "{{\"rmir\":{},\"pisa\":{},\"erasure_sites\":{},\"pisa_reduction_pct\":{:.2}}}",
            level_json(&c.rmir),
            level_json(&c.pisa),
            c.erasure_sites,
            reduction_pct(k.pisa.steps, c.pisa.steps)
        )
    });
    format!(
        "{{\"proof\":{},\"rlimit\":{rlimit},\"why\":{why},\"certified\":{certified}}}",
        string(o.proof().name())
    )
}

/// The `,"opt":…` field of kernel `k`'s JSON object; empty without `--opt`.
pub(crate) fn kernel_field(sc: &Scorecard, k: &KernelReport) -> String {
    match (sc.opt, &k.opt) {
        (true, Some(o)) => format!(",\"opt\":{}", opt_json(k, o)),
        (true, None) => ",\"opt\":null".to_string(),
        (false, _) => String::new(),
    }
}

/// The top-level `,"opt":true` field; empty without `--opt`.
pub(crate) fn top_field(sc: &Scorecard) -> &'static str {
    match sc.opt {
        true => ",\"opt\":true",
        false => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scorecard_opt::tests::level;
    use crate::scorecard_types::{CmosStatus, EntryStatus, WorkloadReport};

    fn kernel(func: &str, memory_backed: bool, opt: Option<KernelOpt>) -> KernelReport {
        KernelReport {
            workload: "w".into(),
            func: format!("recant_workloads::{func}"),
            memory_backed,
            cmos: CmosStatus::NotRequested,
            erasure_sites: 0,
            rmir: level(40),
            pisa: level(42),
            whole_baseline_check: None,
            opt,
        }
    }

    fn card(opt: bool, kernels: Vec<KernelReport>) -> Scorecard {
        Scorecard {
            params: recant_energy::default_set(),
            params_file: "p".into(),
            measured_rv32: false,
            opt,
            workloads: vec![WorkloadReport {
                name: "w".into(),
                domain: "DSP".into(),
                baselines: Vec::new(),
                entry: EntryStatus {
                    name: "e".into(),
                    lifted: false,
                    reason: None,
                    whole: None,
                },
                kernels,
            }],
        }
    }

    fn with(p: Proof) -> Option<KernelOpt> {
        Some(KernelOpt::new(p, level(20), level(17), 0))
    }

    #[test]
    fn only_proved_rows_show_optimized_counts() {
        let sc = card(
            true,
            vec![
                kernel("a::proved", false, with(Proof::Proved { rlimit: 99 })),
                kernel("a::mem", true, with(Proof::Proved { rlimit: 5 })),
                kernel("a::refused", false, with(Proof::Refused("no".into()))),
                kernel("a::unproved", true, with(Proof::Unproved("no Z3".into()))),
                kernel("a::same", false, with(Proof::Unchanged)),
            ],
        );
        let md = section(&sc);
        assert!(md.contains("2 of 5 kernels (1 scalar + 1 memory)"), "{md}");
        assert!(
            md.contains(
                "| w | `a::proved` | scalar | proved | 99 | 40 → 20 | 42 → 17 | 59.5% | 0 |"
            ),
            "{md}"
        );
        assert!(md.contains("| `a::mem` | memory | proved | 5 |"), "{md}");
        for (f, v) in [
            ("a::refused", "refused (not proved): omitted"),
            ("a::unproved", "NOT certified (no Z3): omitted"),
            ("a::same", "unchanged (no rewrite kept)"),
        ] {
            assert!(md.contains(&format!("`{f}`")), "{md}");
            let line = md.lines().find(|l| l.contains(f)).expect("row");
            assert!(line.contains(v), "{line}");
            assert!(line.contains("42 → — | —"), "{line}");
            assert!(!line.contains("17"), "{line}");
        }
        let ks = &sc.workloads[0].kernels;
        let js: Vec<String> = ks.iter().map(|k| kernel_field(&sc, k)).collect();
        assert!(js[0].starts_with(",\"opt\":{\"proof\":\"proved\",\"rlimit\":99,"));
        assert!(js[0].contains("\"pisa_reduction_pct\":59.52"), "{}", js[0]);
        assert!(js[0].contains("\"pisa\":{\"steps\":17,"), "{}", js[0]);
        for (j, name) in js[2..].iter().zip(["refused", "unproved", "unchanged"]) {
            assert!(j.contains(&format!("\"proof\":\"{name}\"")), "{j}");
            assert!(j.contains("\"rlimit\":null"), "{j}");
            assert!(j.ends_with("\"certified\":null}"), "{j}");
        }
        assert_eq!(top_field(&sc), ",\"opt\":true");
    }

    #[test]
    fn without_opt_nothing_is_rendered() {
        let sc = card(false, vec![kernel("a::k", false, None)]);
        assert_eq!(section(&sc), "");
        assert_eq!(kernel_field(&sc, &sc.workloads[0].kernels[0]), "");
        assert_eq!(top_field(&sc), "");
        let md = crate::scorecard_md::markdown(&sc);
        assert!(!md.contains("--opt"), "{md}");
        let json = crate::scorecard_md::json(&sc);
        assert!(!json.contains("\"opt\""), "{json}");
    }
}
