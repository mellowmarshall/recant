#![doc = "The `mir` command: the R-MIR text, Graphviz, JSON, statistics and call graph."]

use crate::{exit::Exit, stages};
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module, Proc};
use recant_mir::print::{expr, head, instr, print, tail};
use recant_syntax::render::string;
use std::path::Path;

#[doc = "The `mir` command's file, optimizer switch, output form and procedure filter."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    #[doc = "The file."]
    pub file: String,
    #[doc = "Rewrite the linear regions first."]
    pub opt: bool,
    #[doc = "Emit Graphviz."]
    pub dot: bool,
    #[doc = "Emit JSON."]
    pub json: bool,
    #[doc = "Show only this procedure."]
    pub proc: Option<String>,
    #[doc = "Show per-procedure instruction counts."]
    pub stats: bool,
    #[doc = "Show the procedure-level call graph."]
    pub callgraph: bool,
}

pub(crate) fn parse<'a>(
    file: String,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<Args, String> {
    let on = |f: &str| get(f).is_some();
    for (a, b) in [
        ("--dot", "--json"),
        ("--stats", "--dot"),
        ("--stats", "--callgraph"),
    ] {
        if on(a) && on(b) {
            return Err(format!("{a} and {b} cannot be combined"));
        }
    }
    let proc = get("--proc").flatten().map(String::from);
    if proc.as_deref() == Some("") {
        return Err("--proc needs a procedure name".into());
    }
    Ok(Args {
        file,
        opt: on("--opt"),
        dot: on("--dot"),
        json: on("--json"),
        proc,
        stats: on("--stats"),
        callgraph: on("--callgraph"),
    })
}

pub(crate) fn command(a: &Args) -> Result<Exit, Exit> {
    let src = stages::read(&a.file)?;
    let module = stages::lowered(&a.file, &src, a.opt)?;
    stages::checked(&module, |_| Ok(()))?;
    let only = a.proc.as_deref().map(|n| select(&module, n)).transpose()?;
    let output = if a.callgraph {
        crate::mir_stats::callgraph(&module, only, a.opt, a.dot, a.json)
    } else if a.stats {
        let memory = memory(&a.file, &src, &module)?;
        crate::mir_stats::stats(&module, only, a.opt, memory, a.json)
    } else if a.dot {
        graph(&module, only)
    } else if a.json {
        structured(&module, memory(&a.file, &src, &module)?, only)
    } else if let Some(k) = only {
        listing(&module, all(&module)[k])
    } else {
        print(&module)
    };
    stages::say(&output)?;
    Ok(Exit::Ok)
}

pub(crate) fn all(m: &Module) -> Vec<&Proc> {
    std::iter::once(&m.main).chain(&m.procs).collect()
}

fn select(m: &Module, name: &str) -> Result<usize, Exit> {
    let procs = all(m);
    procs.iter().position(|p| p.name == name).ok_or_else(|| {
        let names = procs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>();
        stages::fail(
            Exit::Diagnostics,
            format!("no procedure `{name}`; available: {}", names.join(", ")),
        )
    })
}

fn listing(m: &Module, p: &Proc) -> String {
    let mut out = format!("vars {}\n\nproc {}", m.vars.join(" "), p.name);
    if !p.borrowed.is_empty() {
        out += " borrows";
        for slot in &p.borrowed {
            out += &format!(" {slot}");
        }
    }
    out.push('\n');
    for b in &p.blocks {
        out += &format!("{}\n", head(&b.head));
        for i in &b.body {
            out += &format!("  {}\n", instr(m, i));
        }
        out += &format!("  {}\n", tail(&b.tail));
    }
    out
}

fn memory(file: &str, src: &str, m: &Module) -> Result<Option<usize>, Exit> {
    let parsed = recant_syntax::contracts::parse_file(Path::new(file), src).map_err(|ds| {
        stages::report(file, &ds, src);
        Exit::Diagnostics
    })?;
    let declared = parsed
        .main_subject()
        .arrays
        .iter()
        .map(|a| (a.base + a.len) as usize)
        .max();
    if declared.is_some() || !stages::uses_memory(m) {
        return Ok(Some(declared.unwrap_or(0)));
    }
    let runs = crate::named_runs::runs(file, src).map_err(|e| stages::fail(Exit::Usage, e))?;
    Ok(runs
        .iter()
        .filter_map(|r| r.start.len().checked_sub(m.vars.len()))
        .max())
}

pub(crate) fn quoted(label: &str) -> String {
    format!(
        "\"{}\"",
        label
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
    )
}

fn graph(m: &Module, only: Option<usize>) -> String {
    let shown = |pindex: usize| only.is_none_or(|k| k == pindex);
    let mut out = "digraph recant_mir {\n  node [shape=box];\n".to_string();
    let mut stubs = Vec::new();
    for (pindex, p) in std::iter::once(&m.main).chain(&m.procs).enumerate() {
        if !shown(pindex) {
            continue;
        }
        let id = if pindex == 0 {
            "main".into()
        } else {
            format!("proc_{}", pindex - 1)
        };
        out += &format!(
            "  subgraph cluster_{id} {{\n    label={};\n",
            quoted(&p.name)
        );
        for (bindex, b) in p.blocks.iter().enumerate() {
            let mut label = format!("block {bindex}\n{}", head(&b.head));
            for i in &b.body {
                label += &format!("\n{}", instr(m, i));
            }
            label += &format!("\n{}", tail(&b.tail));
            out += &format!("    {id}_b{bindex} [label={}];\n", quoted(&label));
            for (branch, target) in b.tail.labels().iter().enumerate() {
                let destination = p
                    .blocks
                    .iter()
                    .position(|b| b.head.labels().contains(target))
                    .expect("checked label");
                let condition = match &b.tail {
                    Link::Fork(f) => format!(
                        "{} = {} (L{})",
                        expr(&f.cond),
                        if branch == 0 { "true" } else { "false" },
                        target.0
                    ),
                    _ => format!("jump L{}", target.0),
                };
                out += &format!(
                    "    {id}_b{bindex} -> {id}_b{destination} [label={}];\n",
                    quoted(&condition)
                );
            }
        }
        out += "  }\n";
    }
    for (pindex, p) in std::iter::once(&m.main).chain(&m.procs).enumerate() {
        if !shown(pindex) {
            continue;
        }
        let id = if pindex == 0 {
            "main".into()
        } else {
            format!("proc_{}", pindex - 1)
        };
        for (bindex, b) in p.blocks.iter().enumerate() {
            for i in &b.body {
                if let Instr::Call { dir, proc, .. } = i {
                    let callee = &m.procs[*proc];
                    let entry = callee
                        .blocks
                        .iter()
                        .position(|b| {
                            matches!(
                                if *dir == Dir::Forward {
                                    &b.head
                                } else {
                                    &b.tail
                                },
                                Link::Ends(_)
                            )
                        })
                        .expect("checked entry");
                    let word = if *dir == Dir::Forward {
                        "call"
                    } else {
                        "uncall"
                    };
                    out += &format!(
                        "  {id}_b{bindex} -> proc_{proc}_b{entry} [style=dashed,label={}];\n",
                        quoted(&format!("{word} {}", callee.name))
                    );
                    let stub =
                        format!("  proc_{proc}_b{entry} [label={}];\n", quoted(&callee.name));
                    if !shown(*proc + 1) && !stubs.contains(&stub) {
                        stubs.push(stub);
                    }
                }
            }
        }
    }
    out += &stubs.concat();
    out += "}\n";
    out
}

fn procedure(m: &Module, p: &Proc) -> String {
    let blocks = p
        .blocks
        .iter()
        .enumerate()
        .map(|(id, b)| {
            let instrs = b
                .body
                .iter()
                .map(|i| string(&instr(m, i)))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{\"id\":{id},\"head\":{},\"instrs\":[{instrs}],\"tail\":{}}}",
                string(&head(&b.head)),
                string(&tail(&b.tail))
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"name\":{},\"blocks\":[{blocks}]}}", string(&p.name))
}

fn summary(procs: &[&Proc]) -> String {
    let mut counts = [0usize; 9];
    for p in procs {
        counts[0] += 1;
        counts[1] += p.blocks.len();
        for b in &p.blocks {
            counts[2] += b.body.len();
            for i in &b.body {
                let index = match i {
                    Instr::Update { .. } => Some(3),
                    Instr::Swap { .. } => Some(4),
                    Instr::Mem { .. } => Some(5),
                    Instr::Call { .. } => Some(6),
                    Instr::Flag {
                        op: FlagOp::Burn | FlagOp::Unburn,
                        ..
                    } => Some(7),
                    Instr::Flag {
                        op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                        ..
                    } => Some(8),
                    _ => None,
                };
                if let Some(index) = index {
                    counts[index] += 1;
                }
            }
        }
    }
    [
        "procs",
        "blocks",
        "instructions",
        "updates",
        "swaps",
        "mem",
        "calls",
        "burns",
        "parks",
    ]
    .into_iter()
    .zip(counts)
    .map(|(key, count)| format!("{}:{count}", string(key)))
    .collect::<Vec<_>>()
    .join(",")
}

fn structured(m: &Module, memory: Option<usize>, only: Option<usize>) -> String {
    let vars = m
        .vars
        .iter()
        .map(|v| string(v))
        .collect::<Vec<_>>()
        .join(",");
    let memory = memory.map_or_else(|| "null".into(), |n| n.to_string());
    if let Some(k) = only {
        let p = all(m)[k];
        return format!(
            "{{\"vars\":[{vars}],\"memory\":{memory},\"summary\":{{{}}},\"proc\":{}}}\n",
            summary(&[p]),
            procedure(m, p)
        );
    }
    let procs = m
        .procs
        .iter()
        .map(|p| procedure(m, p))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"vars\":[{vars}],\"memory\":{memory},\"summary\":{{{}}},\"main\":{},\"procs\":[{procs}]}}\n",
        summary(&all(m)),
        procedure(m, &m.main)
    )
}
