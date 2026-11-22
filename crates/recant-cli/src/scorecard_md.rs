//! Markdown and JSON renderers for [`crate::scorecard_types::Scorecard`] (#52).
//!
//! Every energy figure preserves the active parameter set's calibration
//! word (`UNCALIBRATED` while the #23 simulation gate is open), dynamic
//! input source label (`sim inputs` vs `assumed inputs`), `omitted` line,
//! and `[I]` / `[SIM on I]` evidence tags. All diagnostic statements are
//! computed dynamically from the [`Scorecard`] data.

use crate::analyze::Tier;
use crate::profile::{CLASSES, Class};
use crate::profile_energy::{gate, word};
use crate::scorecard_types::{CmosStatus, LevelReport, Profitability, Scorecard};
use recant_energy::{Breakeven, EtaBreakeven, Params, Range, Tag, Value};
use recant_syntax::render::string;
use std::collections::BTreeSet;

/// The JSON schema name and version.
pub const SCHEMA: &str = "recant-scorecard/1";

/// Whether `p`'s model inputs (`E_cell`, `D`, `eta`) all come from simulation
/// (matching `recant_energy::label`).
fn inputs_label(p: &Params) -> &'static str {
    let sim = |v: &Value| matches!(v.tag, Tag::Sim | Tag::SimOnI);
    if [&p.e_cell, &p.d, &p.eta.1].into_iter().all(sim) {
        "sim inputs"
    } else {
        "assumed inputs"
    }
}

/// Highest η point in `p.eta.0` (does not assume `p.eta.0` is sorted).
fn highest_eta(p: &Params) -> Option<f64> {
    p.eta.0.iter().copied().max_by(|a, b| a.total_cmp(b))
}

fn tier_text(t: Option<(Tier, f64, f64)>) -> &'static str {
    match t {
        Some((Tier::A, _, _)) => "Tier A",
        Some((Tier::B, _, _)) => "Tier B",
        Some((Tier::Depends, _, _)) => "depends",
        None => "—",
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

fn mult_at_eta(prof: &Profitability, target_eta: f64) -> String {
    let Some(at) = prof
        .estimate
        .at
        .iter()
        .find(|a| (a.eta - target_eta).abs() < 1e-12)
        .or_else(|| prof.estimate.at.last())
    else {
        return "—".to_string();
    };
    match at.ratio.inverse() {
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

fn profitability_json(prof: &Profitability) -> String {
    let by_eta: Vec<String> = prof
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
        "{{\"n_cmos\":{},\"tier\":{},\"eta_breakeven\":{},\"by_eta\":[{}]}}",
        prof.estimate.n_cmos,
        tier_json(prof.tier),
        breakeven_json(prof.breakeven),
        by_eta.join(",")
    )
}

fn level_json(lr: &LevelReport) -> String {
    let counts: Vec<String> = CLASSES
        .iter()
        .map(|(c, n)| format!("{}:{}", string(n), lr.count(*c)))
        .collect();
    let prof = lr
        .profitability
        .as_ref()
        .map_or("null".to_string(), profitability_json);
    format!(
        "{{\"steps\":{},\"finished\":{},\"classes\":{{{}}},\"profitability\":{prof}}}",
        lr.steps,
        lr.finished,
        counts.join(","),
    )
}

fn cmos_json(c: &CmosStatus) -> String {
    match c {
        CmosStatus::Measured(n) => {
            format!("{{\"status\":\"measured\",\"retired\":{n},\"reason\":null}}")
        }
        CmosStatus::Unavailable(why) => {
            format!(
                "{{\"status\":\"unavailable\",\"retired\":null,\"reason\":{}}}",
                string(why)
            )
        }
        CmosStatus::NotRequested => {
            "{\"status\":\"not_requested\",\"retired\":null,\"reason\":null}".to_string()
        }
    }
}

/// Render `sc` as a reproducible Markdown scorecard.
pub fn markdown(sc: &Scorecard) -> String {
    let p = &sc.params;
    let inputs = inputs_label(p);
    let hi_eta = highest_eta(p).unwrap_or(0.985);
    let all_kernels: Vec<_> = sc.workloads.iter().flat_map(|w| &w.kernels).collect();
    let lifted_workloads = sc
        .workloads
        .iter()
        .filter(|w| !w.kernels.is_empty())
        .count();
    let total_kernels = all_kernels.len();
    let measured_kernels = all_kernels
        .iter()
        .filter(|k| matches!(k.cmos, CmosStatus::Measured(_)))
        .count();
    let total_erasures: usize = all_kernels.iter().map(|k| k.erasure_sites).sum();
    let total_rmir_burn: u64 = all_kernels.iter().map(|k| k.rmir.count(Class::Burn)).sum();
    let total_pisa_burn: u64 = all_kernels.iter().map(|k| k.pisa.count(Class::Burn)).sum();

    let mut o = String::new();
    o += "# Beachhead Crypto & DSP Profitability Scorecard (#52)\n\n";
    o += &format!(
        "- **Calibration**: `{} ({}, {inputs}; {})` — parameters `{}`\n",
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
    o += "  - `[RV32IM kernel]`: retired RV32IM instruction count measured on PicoRV32 RTL via `recant_baseline::kernel::count` (`--cmos-rv32`, `Reference::Measured`).\n";
    o += &format!(
        "  - `[{}]`: model inputs (`E_cell/E_CMOS`, `D/E_CMOS`, `eta`) from `{}`.\n",
        p.e_cell.tag.name(),
        sc.params_file
    );
    o += "  - `[I]`: assumed per-class costs (`forward`, `uncompute`, `memory`, `control`, `burn`, `park`) and architectural assumptions.\n";
    o += "- **Scope honesty**: Baseline A reports *whole-workload* RV32IM retired instructions and energy. Kernel-level profitability (`tier`, `M`, `eta*`) is computed **only** when a real measured kernel `N_CMOS` is available (`--cmos-rv32`); kernels without a measured CMOS count report `—` rather than using R-MIR forward counts as a proxy.\n\n";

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

    // Section 2: Lifted kernel step counts, erasure sites, and memory/spill overhead
    o += "\n## 2. Lifted Kernel Step Counts, Erasure Sites & Memory Traffic\n\n";
    o += "Note: R-MIR `memory` counts architectural data-memory accesses; PISA-T `memory` counts both data-memory accesses and register-allocator spill moves.\n\n";
    o += "| Workload | Kernel | Kind | R-MIR Total (fwd/unc/mem/ctrl/burn) | PISA-T Total (fwd/unc/mem/ctrl/burn) | Erasure Sites | PISA-T Mem Share |\n";
    o += "| --- | --- | --- | --- | --- | ---: | ---: |\n";
    for k in &all_kernels {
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

    // Section 3: Kernel-level profitability (ONLY where measured RV32IM N_CMOS exists)
    o += &format!(
        "\n## 3. Measured Kernel Profitability (`M = E_CMOS / E_sys`) & Closed-Form `eta*` (`{}`)\n\n",
        word(p)
    );
    o += &format!(
        "Calibration: `{} ({}, {inputs}; {})`. `M` is shown at `eta = {hi_eta}` (highest η in the set); `eta*` is the closed-form breakeven band (`low..high`, all classes / data-only). Kernels without a measured PicoRV32 `N_CMOS` show `—`.\n\n",
        word(p),
        p.calibration.name,
        gate(p)
    );
    o += &format!(
        "| Kernel | Measured `N_CMOS` (RV32IM) | R-MIR Tier | R-MIR `M` (@{hi_eta}) | R-MIR `eta*` (all / data) | PISA-T Tier | PISA-T `M` (@{hi_eta}) | PISA-T `eta*` (all / data) |\n"
    );
    o += "| --- | --- | --- | --- | --- | --- | --- | --- |\n";
    for k in &all_kernels {
        let cmos_col = match &k.cmos {
            CmosStatus::Measured(n) => format!("{n}"),
            CmosStatus::Unavailable(why) => format!("— ({why})"),
            CmosStatus::NotRequested => "— (run with `--cmos-rv32`)".to_string(),
        };
        let (rm_tier, rm_m, rm_eta) = match &k.rmir.profitability {
            Some(pr) => (
                tier_text(pr.tier).to_string(),
                mult_at_eta(pr, hi_eta),
                format!(
                    "{} / {}",
                    pr.breakeven.range_text(),
                    pr.breakeven.data_only_text()
                ),
            ),
            None => ("—".to_string(), "—".to_string(), "—".to_string()),
        };
        let (pi_tier, pi_m, pi_eta) = match &k.pisa.profitability {
            Some(pr) => (
                tier_text(pr.tier).to_string(),
                mult_at_eta(pr, hi_eta),
                format!(
                    "{} / {}",
                    pr.breakeven.range_text(),
                    pr.breakeven.data_only_text()
                ),
            ),
            None => ("—".to_string(), "—".to_string(), "—".to_string()),
        };
        o += &format!(
            "| `{}` | {} | {} | {} | {} | {} | {} | {} |\n",
            short_func(&k.func),
            cmos_col,
            rm_tier,
            rm_m,
            rm_eta,
            pi_tier,
            pi_m,
            pi_eta,
        );
    }

    // Section 3b: Data-driven Whole-Workload Baseline A Upper-Bound Check
    let whole_checks: Vec<_> = all_kernels
        .iter()
        .filter_map(|k| k.whole_baseline_check.as_ref().map(|c| (k, c)))
        .collect();
    if !whole_checks.is_empty() {
        o += "\n### Whole-Workload Baseline A Upper-Bound `N_CMOS` Check\n\n";
        o += "When a lifted kernel is a strict subset of a Baseline A workload (`N_CMOS_whole >= N_CMOS_kernel`), evaluating PISA-T against the whole-workload retired count yields a conservative upper bound on `M` (and lower bound on `eta*`): a `Tier B` / `eta* never` result here implies `never` at the true kernel `N_CMOS` as well.\n\n";
        o += &format!(
            "| Kernel | Baseline A Row | Whole-Workload `N_CMOS` | PISA-T Tier (vs whole) | PISA-T `M` (@{hi_eta}) | PISA-T `eta*` (all / data) |\n"
        );
        o += "| --- | --- | ---: | --- | --- | --- |\n";
        for (k, chk) in &whole_checks {
            o += &format!(
                "| `{}` | `{}` | {} | {} | {} | {} / {} |\n",
                short_func(&k.func),
                chk.baseline_label,
                chk.n_cmos_whole,
                tier_text(chk.pisa.tier),
                mult_at_eta(&chk.pisa, hi_eta),
                chk.pisa.breakeven.range_text(),
                chk.pisa.breakeven.data_only_text(),
            );
        }
    }

    // Section 4: Dynamically computed diagnostics summary
    o += "\n## 4. Key Diagnostics & Observed Bottlenecks\n\n";
    let refusal_reasons: BTreeSet<&str> = sc
        .workloads
        .iter()
        .filter(|w| !w.entry.lifted)
        .filter_map(|w| w.entry.reason.as_deref())
        .collect();
    let refusal_list: Vec<&str> = refusal_reasons.into_iter().collect();
    o += &format!(
        "- **Coverage**: {lifted_workloads}/{} beachhead workloads have lifted RV32IM kernels ({total_kernels} kernels total; {measured_kernels}/{total_kernels} with measured PicoRV32 `N_CMOS`). Distinct top-level lifter refusals observed: {}.\n",
        sc.workloads.len(),
        if refusal_list.is_empty() {
            "none".to_string()
        } else {
            refusal_list.join("; ")
        }
    );
    o += &format!(
        "- **Erasure overhead**: {total_erasures} erasure sites across all {total_kernels} lifted kernels (R-MIR `burn` steps: {total_rmir_burn}, PISA-T `burn` steps: {total_pisa_burn}).\n"
    );
    if let Some(top_mem) = all_kernels
        .iter()
        .max_by_key(|k| k.pisa.count(Class::Memory))
    {
        let rmir_mem = top_mem.rmir.count(Class::Memory);
        let pisa_mem = top_mem.pisa.count(Class::Memory);
        let extra_mem = pisa_mem.saturating_sub(rmir_mem);
        let pct = if top_mem.pisa.steps > 0 {
            100.0 * pisa_mem as f64 / top_mem.pisa.steps as f64
        } else {
            0.0
        };
        o += &format!(
            "- **Highest PISA-T memory traffic**: `{}` executes {} PISA-T `memory` steps ({:.1}% of {} total PISA-T steps), versus {} architectural R-MIR `memory` steps (+{} memory steps introduced during PISA-T lowering/spilling).\n",
            short_func(&top_mem.func),
            pisa_mem,
            pct,
            top_mem.pisa.steps,
            rmir_mem,
            extra_mem,
        );
    }
    let pisa_tier_a: Vec<&str> = all_kernels
        .iter()
        .filter(|k| {
            matches!(
                k.pisa.profitability.as_ref().and_then(|p| p.tier),
                Some((Tier::A, _, _))
            )
        })
        .map(|k| short_func(&k.func))
        .collect();
    if measured_kernels > 0 {
        o += &format!(
            "- **Measured PISA-T Tier A kernels**: {} of {measured_kernels} measured kernels reach Tier A at PISA-T ({}).\n",
            pisa_tier_a.len(),
            if pisa_tier_a.is_empty() {
                "none".to_string()
            } else {
                pisa_tier_a.join(", ")
            }
        );
    }
    o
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
                    let whole_chk = k.whole_baseline_check.as_ref().map_or(
                        "null".to_string(),
                        |c| {
                            format!(
                                "{{\"baseline_label\":{},\"n_cmos_whole\":{},\"pisa\":{}}}",
                                string(&c.baseline_label),
                                c.n_cmos_whole,
                                profitability_json(&c.pisa)
                            )
                        },
                    );
                    format!(
                        "{{\"func\":{},\"memory_backed\":{},\"cmos\":{},\"erasure_sites\":{},\"rmir\":{},\"pisa\":{},\"whole_baseline_check\":{whole_chk}}}",
                        string(&k.func),
                        k.memory_backed,
                        cmos_json(&k.cmos),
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
        "{{\"schema\":{},\"calibration\":{},\"set\":{},\"inputs\":{},\"gate\":{},\"omitted\":{},\"params\":{},\"measured_rv32\":{},\"workloads\":[{}]}}\n",
        string(SCHEMA),
        string(word(p)),
        string(&p.calibration.name),
        string(inputs_label(p)),
        string(&gate(p)[5..]),
        p.omitted.as_deref().map_or("null".to_string(), string),
        string(&sc.params_file),
        sc.measured_rv32,
        wls.join(",")
    )
}
