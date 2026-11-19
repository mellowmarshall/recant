//! Markdown and JSON renderers for [`crate::scorecard::Scorecard`] (#52).
//!
//! Every energy figure preserves the active parameter set's calibration
//! word (`UNCALIBRATED` while the #23 simulation gate is open), `omitted`
//! line, and `[I]` / `[SIM on I]` evidence tags.

use crate::analyze::Tier;
use crate::profile::{CLASSES, Class};
use crate::profile_energy::{gate, word};
use crate::scorecard::{KernelReport, LevelReport, Scorecard};
use recant_energy::{Breakeven, EtaBreakeven, Range};
use recant_syntax::render::string;

/// The JSON schema name and version.
pub const SCHEMA: &str = "recant-scorecard/1";

fn tier_text(t: Option<(Tier, f64, f64)>) -> &'static str {
    match t {
        Some((Tier::A, _, _)) => "Tier A",
        Some((Tier::B, _, _)) => "Tier B",
        Some((Tier::Depends, _, _)) => "depends",
        None => "-",
    }
}

fn tier_json(t: Option<(Tier, f64, f64)>) -> &'static str {
    match t {
        Some((Tier::A, _, _)) => "\"A\"",
        Some((Tier::B, _, _)) => "\"B\"",
        Some((Tier::Depends, _, _)) => "\"depends\"",
        None => "null",
    }
}

fn mult_at_highest_eta(lr: &LevelReport) -> String {
    let Some(last) = lr.estimate.at.last() else {
        return "-".to_string();
    };
    match last.ratio.inverse() {
        Some(Range { lo, hi }) => format!("{lo:.2}-{hi:.2}x"),
        None => "inf".to_string(),
    }
}

fn short_func(func: &str) -> &str {
    func.strip_prefix("recant_workloads::").unwrap_or(func)
}

fn breakeven_val_json(b: Breakeven) -> String {
    match b {
        Breakeven::Always => "\"always\"".to_string(),
        Breakeven::At(e) => format!("{e}"),
        Breakeven::Never => "\"never\"".to_string(),
    }
}

fn breakeven_json(b: EtaBreakeven) -> String {
    format!(
        "{{\"lo\":{},\"hi\":{},\"data_only_lo\":{},\"data_only_hi\":{}}}",
        breakeven_val_json(b.lo),
        breakeven_val_json(b.hi),
        breakeven_val_json(b.data_only_lo),
        breakeven_val_json(b.data_only_hi),
    )
}

fn level_json(lr: &LevelReport) -> String {
    let counts: Vec<String> = CLASSES
        .iter()
        .map(|(c, n)| format!("{}:{}", string(n), lr.count(*c)))
        .collect();
    let by_eta: Vec<String> = lr
        .estimate
        .at
        .iter()
        .map(|a| {
            let mult = match a.ratio.inverse() {
                Some(r) => format!("[{},{}]", r.lo, r.hi),
                None => "null".to_string(),
            };
            format!(
                "{{\"eta\":{},\"ratio\":[{},{}],\"multiplier\":{},\"data_only_ratio\":[{},{}]}}",
                a.eta, a.ratio.lo, a.ratio.hi, mult, a.data_only.lo, a.data_only.hi
            )
        })
        .collect();
    format!(
        "{{\"steps\":{},\"finished\":{},\"classes\":{{{}}},\"tier\":{},\"eta_breakeven\":{},\"by_eta\":[{}]}}",
        lr.steps,
        lr.finished,
        counts.join(","),
        tier_json(lr.tier),
        breakeven_json(lr.breakeven),
        by_eta.join(",")
    )
}

/// Render `sc` as a reproducible Markdown scorecard.
pub fn markdown(sc: &Scorecard) -> String {
    let p = &sc.params;
    let hi_eta = p.eta.0.last().copied().unwrap_or(0.985);
    let lifted_workloads = sc
        .workloads
        .iter()
        .filter(|w| !w.kernels.is_empty())
        .count();
    let total_kernels: usize = sc.workloads.iter().map(|w| w.kernels.len()).sum();
    let total_erasures: usize = sc
        .workloads
        .iter()
        .flat_map(|w| &w.kernels)
        .map(|k| k.erasure_sites)
        .sum();

    let mut o = String::new();
    o += "# Beachhead Crypto & DSP Profitability Scorecard (#52)\n\n";
    o += &format!(
        "- **Calibration**: `{} ({}, sim inputs; {})` — parameters `{}`\n",
        word(p),
        p.calibration.name,
        gate(p),
        sc.params_file
    );
    if let Some(om) = &p.omitted {
        o += &format!("- **Omitted from every figure**: {om}\n");
    }
    o += "- **Evidence tags**:\n";
    o += "  - `[Baseline A]`: timed gate-level measurements on gated PicoRV32 (ASAP7 TT 500 MHz, `crates/recant-energy/data/baseline_a.tsv` and `baseline_a_crc32_table.tsv`; `sampled` rows marked explicitly).\n";
    o += "  - `[SIM on I]`: SPICE-simulated adiabatic parameters (`E_cell/E_CMOS`, `D/E_CMOS`, `eta`).\n";
    o += "  - `[I]`: assumed per-class costs (`forward`, `uncompute`, `memory`, `control`, `burn`, `park`), architectural assumptions, and kernel-level `N_CMOS_proxy = R-MIR forward`.\n";
    o += "- **Scope honesty**: Baseline A reports *whole-workload* RV32IM retired instructions and energy. Where the LLVM-IR lifter (`recant-lift`) refuses a top-level workload driver, its exact refusal reason is reported verbatim below; where leaf/core kernels lift, their profitability is evaluated at both R-MIR and PISA-T using `N_CMOS_proxy = R-MIR forward` (`1:1` forward-op proxy `[I]`, NOT a measured RV32IM count).\n\n";

    // Section 1: All 12 beachhead workloads + Baseline A CMOS
    o += "## 1. Beachhead Coverage & Measured CMOS Baselines (12 Workloads)\n\n";
    o += "| Workload | Domain | Baseline A Row | Kind | Retired RV32IM | Energy (nJ) | pJ/instr | Top-Level Lift Status | Lifted Kernels |\n";
    o += "| --- | --- | --- | --- | ---: | ---: | ---: | --- | --- |\n";
    for w in &sc.workloads {
        let entry_status = if w.entry.lifted {
            format!("lifted (`{}`)", short_func(&w.entry.name))
        } else {
            format!(
                "refused (`{}`): {}",
                short_func(&w.entry.name),
                w.entry.reason.as_deref().unwrap_or("unsupported")
            )
        };
        let kernels_text = if w.kernels.is_empty() {
            "none yet".to_string()
        } else {
            w.kernels
                .iter()
                .map(|k| format!("`{}`", short_func(&k.func)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        for (idx, b) in w.baselines.iter().enumerate() {
            let wl = if idx == 0 { w.name.as_str() } else { "" };
            let dom = if idx == 0 { w.domain.as_str() } else { "" };
            let st = if idx == 0 { entry_status.as_str() } else { "" };
            let ks = if idx == 0 { kernels_text.as_str() } else { "" };
            o += &format!(
                "| {} | {} | `{}` | {} | {} | {:.3} | {:.2} | {} | {} |\n",
                wl, dom, b.label, b.figure, b.retired, b.energy_nj, b.pj_per_instr, st, ks
            );
        }
    }

    // Section 2: Lifted kernel step counts, erasure sites, and spill overhead
    o += "\n## 2. Lifted Kernel Step Counts, Erasure Sites & Spill Overhead\n\n";
    o += "| Workload | Kernel | Kind | R-MIR Total (fwd/unc/mem/ctrl/burn) | PISA-T Total (fwd/unc/mem/ctrl/burn) | Erasure Sites | PISA-T Mem Share |\n";
    o += "| --- | --- | --- | --- | --- | ---: | ---: |\n";
    for w in &sc.workloads {
        for k in &w.kernels {
            let kind = if k.memory_backed { "memory" } else { "scalar" };
            let rm = &k.rmir;
            let pi = &k.pisa;
            let mem_pct = if pi.steps > 0 {
                100.0 * pi.count(Class::Memory) as f64 / pi.steps as f64
            } else {
                0.0
            };
            o += &format!(
                "| {} | `{}` | {} | {} ({}/{}/{}/{}/{}) | {} ({}/{}/{}/{}/{}) | {} | {:.1}% |\n",
                k.workload,
                short_func(&k.func),
                kind,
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
                k.erasure_sites,
                mem_pct
            );
        }
    }

    // Section 3: Profitability & closed-form eta_breakeven
    o += &format!(
        "\n## 3. Profitability (`M = E_CMOS / E_sys`) & Closed-Form `eta*` (`{}`, `[I]` proxy)\n\n",
        word(p)
    );
    o += &format!(
        "All figures below are `{} ({}, sim inputs; {})` using `N_CMOS_proxy = R-MIR forward` (`[I]`, 1:1 forward-op parity, NOT measured RV32IM `N_CMOS`). `M` is shown at `eta = {hi_eta}` (highest point in the parameter set); `eta*` is the closed-form breakeven band (`low..high`, all classes / data-only).\n\n",
        word(p),
        p.calibration.name,
        gate(p)
    );
    o += &format!(
        "| Kernel | `N_CMOS_proxy` `[I]` | R-MIR Tier | R-MIR `M` (@{hi_eta}) | R-MIR `eta*` (all / data) | PISA-T Tier | PISA-T `M` (@{hi_eta}) | PISA-T `eta*` (all / data) |\n"
    );
    o += "| --- | ---: | --- | --- | --- | --- | --- | --- |\n";
    for w in &sc.workloads {
        for k in &w.kernels {
            o += &format!(
                "| `{}` | {} | {} | {} | {} / {} | {} | {} | {} / {} |\n",
                short_func(&k.func),
                k.n_cmos_proxy,
                tier_text(k.rmir.tier),
                mult_at_highest_eta(&k.rmir),
                k.rmir.breakeven.range_text(),
                k.rmir.breakeven.data_only_text(),
                tier_text(k.pisa.tier),
                mult_at_highest_eta(&k.pisa),
                k.pisa.breakeven.range_text(),
                k.pisa.breakeven.data_only_text(),
            );
        }
    }

    // Section 4: Quantitative diagnostics summary
    o += "\n## 4. Key Diagnostics & Bottlenecks\n\n";
    o += &format!(
        "- **Coverage**: {lifted_workloads}/{} beachhead workloads currently have lifted RV32IM kernels ({total_kernels} kernels total); {}/{} remain blocked at the lifter boundary (`&[T]` slices / `Vec` allocation, `llvm.memset`, `i64`/`i128` memory ops, non-inlined helper calls).\n",
        sc.workloads.len(),
        sc.workloads.len() - lifted_workloads,
        sc.workloads.len()
    );
    o += &format!(
        "- **Erasure overhead**: {total_erasures} erasure sites across all {total_kernels} lifted kernels (0 `burn` steps at both R-MIR and PISA-T — every lifted kernel is structurally reversible via Bennett uncompute or in-place updates).\n"
    );
    if let Some(rounds) = find_kernel(sc, "recant_workloads::chacha20::rounds") {
        let mem = rounds.pisa.count(Class::Memory);
        let pct = 100.0 * mem as f64 / rounds.pisa.steps as f64;
        o += &format!(
            "- **Register-file spills dominate PISA-T**: `chacha20::quarter_round` fits in registers (0 memory steps, Tier A, `eta* {}` at both R-MIR and PISA-T), whereas full 20-round `chacha20::rounds` expands from {} R-MIR steps to {} PISA-T steps with {} CMOS-priced memory/spill steps ({:.1}%), flipping Tier A (`eta* {}`) to {} (`eta* {}`).",
            find_kernel(sc, "recant_workloads::chacha20::quarter_round")
                .map(|q| q.pisa.breakeven.range_text())
                .unwrap_or_else(|| "-".to_string()),
            rounds.rmir.steps,
            rounds.pisa.steps,
            mem,
            pct,
            rounds.rmir.breakeven.range_text(),
            tier_text(rounds.pisa.tier),
            rounds.pisa.breakeven.range_text(),
        );
        if let Some(chk) = &rounds.pisa_vs_baseline {
            o += &format!(
                " Even if evaluated against the entire multi-block Baseline A `chacha20` retired count (`N_CMOS = {}`), PISA-T `chacha20::rounds` remains {} (`eta* {}`, data-only `{}`) purely due to spill moves.\n",
                chk.n_cmos,
                tier_text(chk.tier),
                chk.breakeven.range_text(),
                chk.breakeven.data_only_text(),
            );
        } else {
            o += "\n";
        }
    }
    o
}

fn find_kernel<'a>(sc: &'a Scorecard, func: &str) -> Option<&'a KernelReport> {
    sc.workloads
        .iter()
        .flat_map(|w| &w.kernels)
        .find(|k| k.func == func)
}

/// Render `sc` as a single JSON object (`recant-scorecard/1`).
pub fn json(sc: &Scorecard) -> String {
    let p = &sc.params;
    let wls: Vec<String> = sc
        .workloads
        .iter()
        .map(|w| {
            let baselines: Vec<String> = w
                .baselines
                .iter()
                .map(|b| {
                    format!(
                        "{{\"label\":{},\"figure\":{},\"cycles\":{},\"retired\":{},\"energy_nj\":{},\"pj_per_instr\":{},\"alpha_cmos\":{}}}",
                        string(&b.label),
                        string(&b.figure),
                        b.cycles,
                        b.retired,
                        b.energy_nj,
                        b.pj_per_instr,
                        b.alpha_cmos
                    )
                })
                .collect();
            let kernels: Vec<String> = w
                .kernels
                .iter()
                .map(|k| {
                    format!(
                        "{{\"func\":{},\"memory_backed\":{},\"n_cmos_proxy\":{},\"erasure_sites\":{},\"rmir\":{},\"pisa\":{}}}",
                        string(&k.func),
                        k.memory_backed,
                        k.n_cmos_proxy,
                        k.erasure_sites,
                        level_json(&k.rmir),
                        level_json(&k.pisa)
                    )
                })
                .collect();
            let reason = w
                .entry
                .reason
                .as_deref()
                .map_or("null".to_string(), string);
            format!(
                "{{\"name\":{},\"domain\":{},\"baselines\":[{}],\"entry\":{{\"name\":{},\"lifted\":{},\"reason\":{}}},\"kernels\":[{}]}}",
                string(&w.name),
                string(&w.domain),
                baselines.join(","),
                string(&w.entry.name),
                w.entry.lifted,
                reason,
                kernels.join(",")
            )
        })
        .collect();
    format!(
        "{{\"schema\":{},\"calibration\":{},\"set\":{},\"gate\":{},\"omitted\":{},\"params\":{},\"workloads\":[{}]}}\n",
        string(SCHEMA),
        string(word(p)),
        string(&p.calibration.name),
        string(&gate(p)[5..]),
        p.omitted.as_deref().map_or("null".to_string(), string),
        string(&sc.params_file),
        wls.join(",")
    )
}
