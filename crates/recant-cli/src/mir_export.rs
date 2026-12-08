use crate::{exit::Exit, stages};
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module, Proc};
use recant_mir::print::{expr, head, instr, print, tail};
use recant_syntax::render::string;
use std::path::Path;

pub(crate) fn command(file: &str, opt: bool, dot: bool, json: bool) -> Result<Exit, Exit> {
    let src = stages::read(file)?;
    let module = stages::lowered(file, &src, opt)?;
    stages::checked(&module, |_| Ok(()))?;
    let output = if dot {
        graph(&module)
    } else if json {
        structured(&module, memory(file, &src, &module)?)
    } else {
        print(&module)
    };
    stages::say(&output)?;
    Ok(Exit::Ok)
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

fn quoted(label: &str) -> String {
    format!(
        "\"{}\"",
        label
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
    )
}

fn graph(m: &Module) -> String {
    let mut out = "digraph recant_mir {\n  node [shape=box];\n".to_string();
    for (pindex, p) in std::iter::once(&m.main).chain(&m.procs).enumerate() {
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
                }
            }
        }
    }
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

fn structured(m: &Module, memory: Option<usize>) -> String {
    let mut counts = [0usize; 9];
    for p in std::iter::once(&m.main).chain(&m.procs) {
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
    let summary = [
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
    .join(",");
    let vars = m
        .vars
        .iter()
        .map(|v| string(v))
        .collect::<Vec<_>>()
        .join(",");
    let procs = m
        .procs
        .iter()
        .map(|p| procedure(m, p))
        .collect::<Vec<_>>()
        .join(",");
    let memory = memory.map_or_else(|| "null".into(), |n| n.to_string());
    format!(
        "{{\"vars\":[{vars}],\"memory\":{memory},\"summary\":{{{summary}}},\"main\":{},\"procs\":[{procs}]}}\n",
        procedure(m, &m.main)
    )
}
