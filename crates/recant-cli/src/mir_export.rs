#![doc = "The `mir` command: the R-MIR text, Graphviz, JSON, statistics and call graph."]

use crate::{exit::Exit, stages};
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module, Proc};
use recant_mir::print::{expr, head, instr, print, tail};
use recant_syntax::render::string;
use std::path::Path;

#[doc = "The `mir` command's file, optimizer switch, output form and procedure filter."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    #[doc = "The file; empty when the input is standard input."]
    pub file: String,
    #[doc = "The rewrites of `--opt`, `--opt-pebble`, `--opt-park` and `--opt-sched`."]
    pub opt: crate::opt_pebble::Opt,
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
    #[doc = "Show the inverse: `main` as `run --backward` runs it, or the selected procedure as `uncall` runs it."]
    pub invert: bool,
    #[doc = "Refuse a selected scope that holds a `burn` or `unburn`."]
    pub zero_burn: bool,
    #[doc = "Write the output to this file instead of stdout."]
    pub out: Option<String>,
    #[doc = "Read the one source from standard input (`-`)."]
    pub stdin: bool,
    #[doc = "The name of standard input in the output; its directory resolves imports."]
    pub stdin_filepath: Option<String>,
}

impl Args {
    #[doc = "The input's name: the file, or the name of standard input."]
    pub fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

pub(crate) fn parse<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<Args, String> {
    let on = |f: &str| get(f).is_some();
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let Some(second) = files.get(1) {
        return Err(format!("a second file `{second}`"));
    }
    if let (true, Some(file)) = (stdin, files.first()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `mir` takes one input"
        ));
    }
    if !stdin && files.is_empty() {
        return Err("no input file".into());
    }
    let stdin_filepath = get("--stdin-filepath").flatten();
    if on("--stdin-filepath") {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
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
    let out = get("-o").flatten().map(String::from);
    if out.as_deref() == Some("") {
        return Err("-o needs a file path".into());
    }
    Ok(Args {
        file: files.pop().unwrap_or_default(),
        opt: crate::opt_pebble::Opt::of(get)?,
        dot: on("--dot"),
        json: on("--json"),
        proc,
        stats: on("--stats"),
        callgraph: on("--callgraph"),
        invert: on("--invert"),
        zero_burn: on("--zero-burn"),
        out,
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
    })
}

pub(crate) fn command(a: &Args) -> Result<Exit, Exit> {
    let name = a.path();
    let src = if a.stdin {
        crate::check_gate::read_stdin()?
    } else {
        stages::read(&a.file)?
    };
    let need_layout =
        !a.callgraph && (a.stats || (!a.dot && a.json)) && crate::named_runs::has_named(&src);
    let (mut module, declared, layout) = lower_once(name, &src, a.opt, need_layout)?;
    let opt = a.opt.on();
    stages::checked(&module, |_| Ok(()))?;
    let only = a.proc.as_deref().map(|n| select(&module, n)).transpose()?;
    if a.invert {
        match only {
            None | Some(0) => module = recant_mir::invert::module(&module),
            Some(k) => module.procs[k - 1] = recant_mir::invert::proc(&module.procs[k - 1]),
        }
        stages::checked(&module, |_| Ok(()))?;
    }
    if a.zero_burn {
        zero_burn(a, &module, only)?;
    }
    let output = if a.callgraph {
        crate::mir_stats::callgraph(&module, only, opt, a.dot, a.json)
    } else if a.stats {
        let memory = memory(&src, &module, declared, layout.as_ref())?;
        crate::mir_stats::stats(&module, only, opt, memory, a.json)
    } else if a.dot {
        graph(&module, only)
    } else if a.json {
        structured(
            &module,
            memory(&src, &module, declared, layout.as_ref())?,
            only,
        )
    } else if let Some(k) = only {
        listing(&module, all(&module)[k])
    } else {
        print(&module)
    };
    match &a.out {
        Some(path) => std::fs::write(path, &output)
            .map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))?,
        None => stages::say(&output)?,
    }
    Ok(Exit::Ok)
}

fn zero_burn(a: &Args, m: &Module, only: Option<usize>) -> Result<(), Exit> {
    let procs = all(m);
    let scope = match only {
        Some(k) => vec![procs[k]],
        None => procs,
    };
    let burns = crate::zero_burn_gate::burns(scope);
    if burns == 0 {
        return Ok(());
    }
    let place = match only {
        Some(k) => format!("procedure `{}` of {}", all(m)[k].name, a.path()),
        None => a.path().to_owned(),
    };
    Err(crate::zero_burn_gate::refusal(&place, burns))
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

fn lower_once(
    file: &str,
    src: &str,
    opt: crate::opt_pebble::Opt,
    need_layout: bool,
) -> Result<
    (
        Module,
        Option<usize>,
        Option<recant_syntax::contracts::CapturedLayout>,
    ),
    Exit,
> {
    let (contracted, layout, _) =
        recant_syntax::contracts::parse_file_with_layout_result(Path::new(file), src, need_layout)
            .map_err(|ds| {
                stages::report(file, &ds, src);
                Exit::Diagnostics
            })?;
    let declared = recant_ast::contracts::declared_words(&contracted.arrays).map(|n| n as usize);
    let (module, _) = recant_mir::lower::lower_contracted(&contracted).map_err(|ds| {
        stages::report(file, &ds, src);
        Exit::Diagnostics
    })?;
    let parts = (src, &contracted);
    let pebble = crate::opt_pebble::Pebble::new(opt, file, None, parts, &module);
    let park = crate::opt_park::Park::new(opt, file, parts, &module);
    let module = crate::opt_pebble::optimized(opt, pebble.as_ref(), park.as_ref(), module)?;
    Ok((module, declared, layout))
}

fn memory(
    src: &str,
    m: &Module,
    declared: Option<usize>,
    layout: Option<&recant_syntax::contracts::CapturedLayout>,
) -> Result<Option<usize>, Exit> {
    if declared.is_some() || !m.uses_memory() {
        return Ok(Some(declared.unwrap_or(0)));
    }
    let runs = crate::named_runs::runs_prepared(src, m, layout)
        .map_err(|e| stages::fail(Exit::Usage, e))?;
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
