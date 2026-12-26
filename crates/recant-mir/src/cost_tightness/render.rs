use super::{ProcTightness, TightnessReport};
use crate::law_audit::LAW_AUDIT_SCHEMA_VERSION;
use crate::report_json::{
    md_cell, push_opt_f64, push_opt_str, push_opt_u64, push_opt_usize, push_str,
};
use crate::target::TargetArch;
use std::fmt::Write;

fn procedure(out: &mut String, proc: &ProcTightness) {
    out.push_str(r#"{"architectures":["#);
    for (i, a) in proc.architectures.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, r#"{{"arch":"{}","dynamic_max":"#, a.arch);
        push_opt_u64(out, a.dynamic_max);
        out.push_str(r#","static_bound":"#);
        push_opt_u64(out, a.static_bound);
        let _ = write!(out, r#","status":"{:?}","tightness_ratio":"#, a.status);
        push_opt_f64(out, a.tightness_ratio);
        out.push_str(r#","witness_input":"#);
        push_opt_usize(out, a.witness_input);
        out.push('}');
    }
    out.push_str(r#"],"name":"#);
    push_str(out, &proc.name);
    out.push_str(r#","proc_index":"#);
    push_opt_usize(out, proc.proc_index);
    out.push_str(r#","refusal":"#);
    push_opt_str(out, proc.refusal.as_deref());
    out.push('}');
}

pub(super) fn json(r: &TightnessReport) -> String {
    let mut out = String::from(r#"{"main":"#);
    procedure(&mut out, &r.main);
    out.push_str(r#","procs":["#);
    for (i, p) in r.procs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        procedure(&mut out, p);
    }
    out.push_str(r#"],"runs":["#);
    for (i, run) in r.runs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"costs":["#);
        for (j, (arch, price)) in TargetArch::ALL.into_iter().zip(run.costs).enumerate() {
            if j > 0 {
                out.push(',');
            }
            let _ = write!(out, r#"{{"arch":"{arch}","cost":{price}}}"#);
        }
        let e = run.events;
        let _ = write!(
            out,
            r#"],"events":{{"block_ends":{},"burn_ops":{},"exec_instrs":{},"io_ops":{},"mem_ops":{},"park_wake_ops":{}}},"input_index":{},"stop":"#,
            e.block_ends,
            e.burn_ops,
            e.exec_instrs,
            e.io_ops,
            e.mem_ops,
            e.park_wake_ops,
            run.input_index
        );
        push_opt_str(&mut out, run.stop.map(|s| s.name()));
        out.push('}');
    }
    let _ = write!(
        out,
        r#"],"schema_version":"{LAW_AUDIT_SCHEMA_VERSION}","sound":{},"step_limit":{}}}"#,
        r.sound, r.step_limit
    );
    out
}

fn display(n: Option<impl ToString>) -> String {
    n.map_or_else(|| "—".into(), |v| v.to_string())
}

pub(super) fn markdown(r: &TightnessReport) -> String {
    let mut out = format!(
        "# R-MIR cost tightness\n\nSchema {LAW_AUDIT_SCHEMA_VERSION} · sound {} · {} steps per run · analytical model units\n\n",
        r.sound, r.step_limit
    );
    out.push_str("| Procedure | Target | Static | Dynamic max | Ratio | Input | Status | Refusal |\n|---|---|---:|---:|---:|---:|---|---|\n");
    for p in std::iter::once(&r.main).chain(&r.procs) {
        for a in &p.architectures {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {:?} | {} |",
                md_cell(&p.name),
                a.arch,
                display(a.static_bound),
                display(a.dynamic_max),
                display(a.tightness_ratio.filter(|x| x.is_finite())),
                display(a.witness_input),
                a.status,
                md_cell(p.refusal.as_deref().unwrap_or(""))
            );
        }
    }
    out.push_str("\n| Input | Instructions | Block ends | Memory | Park/wake | Burn | I/O | Stop |\n|---:|---:|---:|---:|---:|---:|---:|---|\n");
    for run in &r.runs {
        let e = run.events;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} |",
            run.input_index,
            e.exec_instrs,
            e.block_ends,
            e.mem_ops,
            e.park_wake_ops,
            e.burn_ops,
            e.io_ops,
            display(run.stop)
        );
    }
    out
}
