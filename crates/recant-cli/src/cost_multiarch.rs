#![doc = "Module-wide cost projections and charge lifecycle reports for recant cost."]

use crate::args_cost::{CostCmd, CostFormat};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages;
use recant_mir::charge_audit::{self, ChargeAudit};
use recant_mir::cost_report::{self, CostReport, ProcCostBound};
use std::fmt::Write;

fn projections(a: &CostCmd, c: &Costed) -> CostReport {
    let mut report = cost_report::report(&c.module);
    if let Some(target) = a.target {
        for proc in std::iter::once(&mut report.main).chain(&mut report.procs) {
            if let ProcCostBound::Bounded(rows) = &mut proc.bound {
                rows.retain(|row| row.arch == target);
            }
        }
        report.main_ranking = report.main.ranking();
    }
    report
}

fn cost_text(report: &CostReport) -> String {
    let mut text = format!(
        "{}: {} (dimensionless model units, measured_hardware_energy: {})\n",
        report.module_name, report.provenance.kind, report.provenance.measured_hardware_energy
    );
    for proc in std::iter::once(&report.main).chain(&report.procs) {
        let _ = writeln!(text, "{}:", proc.name);
        match &proc.bound {
            ProcCostBound::Skipped => text.push_str("  skipped\n"),
            ProcCostBound::Unbounded(reason) => {
                let _ = writeln!(text, "  unbounded: {}", reason.reason);
            }
            ProcCostBound::Bounded(_) => {
                for rank in proc.ranking() {
                    let row = proc.arch_projection(rank.arch).expect("ranked projection");
                    let _ = writeln!(
                        text,
                        "  #{} {} total={} execution={} hold={} burn={} depth={}",
                        rank.rank,
                        rank.arch,
                        rank.total_cost,
                        rank.execution_cost,
                        row.projection.hold_cost,
                        rank.burn_penalty,
                        rank.depth
                    );
                    let b = row.breakdown;
                    for (name, entry) in [
                        ("arithmetic", b.arithmetic),
                        ("xor_swap", b.xor_swap),
                        ("control", b.control),
                        ("memory", b.memory),
                        ("call_uncall", b.call_uncall),
                        ("park_wake", b.park_wake),
                        ("burn", b.burn),
                        ("io", b.io),
                    ] {
                        let _ =
                            writeln!(text, "    {name} count={} cost={}", entry.count, entry.cost);
                    }
                }
            }
        }
    }
    text
}

fn audit_text(audit: &ChargeAudit) -> String {
    let mut text = format!(
        "{}: {} ({})\ninvolution holds: {}\npark={} wake={} burn={}\n",
        audit.module_name,
        audit.classification.as_str(),
        audit.classification_reason,
        audit.involution.holds,
        audit.park_sites().count(),
        audit.wake_sites().count(),
        audit.burn_sites().count()
    );
    for site in &audit.sites {
        let _ = writeln!(
            text,
            "  {} b{}:i{} {}",
            site.proc_name, site.block, site.instr_index, site.instruction
        );
    }
    for fault in &audit.park_violations {
        let _ = writeln!(
            text,
            "  {} {}: {}",
            fault.proc_name, fault.code_id, fault.message
        );
    }
    text
}

fn module_name(id: &str, format: CostFormat) -> String {
    if format == CostFormat::Markdown {
        id.replace(char::is_control, " ")
            .replace('`', "&#96;")
            .replace('\\', "&#92;")
    } else {
        id.to_owned()
    }
}

pub(crate) fn write(a: &CostCmd, c: &Costed, refused: bool) -> Result<Exit, Exit> {
    let costs = (a.multi_arch || a.target.is_some()).then(|| {
        let mut report = projections(a, c);
        report.module_name = module_name(&c.id, a.format);
        match a.format {
            CostFormat::Human => cost_text(&report),
            CostFormat::Json => report.to_json(),
            CostFormat::Markdown => report.to_markdown(),
        }
    });
    let mut failed = refused;
    let charge = a.charge_audit.then(|| {
        let mut audit = charge_audit::audit(&c.module);
        audit.module_name = module_name(&c.id, a.format);
        failed |= !audit.is_sound();
        match a.format {
            CostFormat::Human => audit_text(&audit),
            CostFormat::Json => audit.to_json(),
            CostFormat::Markdown => audit.to_markdown(),
        }
    });
    let output = match (costs, charge) {
        (Some(cost), Some(audit)) if a.format == CostFormat::Json => {
            format!(r#"{{"cost_report":{cost},"charge_audit":{audit}}}"#)
        }
        (Some(cost), Some(audit)) => format!("{cost}\n{audit}"),
        (Some(single), None) | (None, Some(single)) => single,
        (None, None) => return Err(Exit::Internal),
    };
    stages::say(&output)?;
    if !output.ends_with('\n') {
        stages::say("\n")?;
    }
    Ok(if failed { Exit::Diagnostics } else { Exit::Ok })
}
