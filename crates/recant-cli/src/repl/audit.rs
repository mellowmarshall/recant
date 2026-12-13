#![doc = "Static R-MIR site audits for `recant repl`: `:parks`, `:ios`, `:calls`, `:branches`, `:mems`, `:swaps`, `:burns`, `:updates`, `:horizons`, `:ins`, and `:outs`."]

use super::exec::Limits;
use super::inspect::{procedures, session, session_with_layout, with};
use super::session::Defs;
use super::{Reply, render};
use recant_mir::ir::{Dir, FlagOp, Instr, Link, MemOp, Module, Proc, Region, UpdateOp, Value};
use recant_syntax::render::string;
use std::collections::HashMap;

fn carry(slot: &mut HashMap<Value, usize>, dst: Value, src: Value) -> Option<usize> {
    let at = slot.get(&src).copied();
    slot.extend(at.map(|i| (dst, i)));
    at
}

fn label_map(
    layout: Option<&recant_syntax::contracts::CapturedLayout>,
) -> Option<HashMap<String, String>> {
    let layout = layout?.as_ref().ok()?;
    let mut map: HashMap<String, String> = layout.scalar_leaves.iter().cloned().collect();
    for wide in &layout.wide_scalars {
        let [lo, hi] = &wide.words;
        map.insert(lo.clone(), format!("{}.lo", wide.path));
        map.insert(hi.clone(), format!("{}.hi", wide.path));
    }
    Some(map)
}

fn slot_name(
    slot: &HashMap<Value, usize>,
    vars: &[String],
    labels: Option<&HashMap<String, String>>,
    value: Value,
) -> String {
    slot.get(&value)
        .copied()
        .and_then(|i| vars.get(i))
        .map_or_else(
            || format!("%{}", value.0),
            |n| match labels {
                Some(map) => map.get(n).cloned().unwrap_or_else(|| n.clone()),
                None => render::label(n),
            },
        )
}

#[doc = "Walk every instruction of `p` in block and instruction order, tracking each SSA value's store slot from each block head."]
fn walk_slots(p: &Proc, mut visit: impl FnMut(&Instr, &HashMap<Value, usize>)) {
    for block in &p.blocks {
        let head = block.head.values().iter().enumerate();
        let mut slot: HashMap<Value, usize> = head.map(|(i, v)| (*v, i)).collect();
        for instr in &block.body {
            visit(instr, &slot);
            match instr {
                Instr::Update { dst, src, .. }
                | Instr::Mem { dst, src, .. }
                | Instr::Flag { dst, src, .. } => {
                    carry(&mut slot, *dst, *src);
                }
                Instr::Swap { dst, src } => {
                    carry(&mut slot, dst.0, src.0);
                    carry(&mut slot, dst.1, src.1);
                }
                Instr::Call { results, .. } => {
                    slot = results.iter().enumerate().map(|(i, v)| (*v, i)).collect();
                }
            }
        }
    }
}

#[doc = "The flag sites of `:parks` and `:ios`: every flag instruction `op_name` names, by procedure in the order of `:procs` and then in block and instruction order, with the store variable it acts on; nothing is changed."]
fn flag_sites(
    defs: &Defs,
    limits: Limits,
    title: &str,
    empty: &str,
    op_name: fn(FlagOp) -> Option<&'static str>,
) -> Result<Reply, String> {
    let (built, module) = session_with_layout(defs, limits.opt)?;
    let labels = label_map(built.layout.as_ref());
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(&str, &str, String)> = Vec::new();
    for p in procs.into_iter().chain(&module.procs) {
        walk_slots(p, |instr, slot| {
            let Instr::Flag { op, src, .. } = instr else {
                return;
            };
            let Some(name) = op_name(*op) else {
                return;
            };
            sites.push((
                p.name.as_str(),
                name,
                slot_name(slot, &module.vars, labels.as_ref(), *src),
            ));
        });
    }
    let lines: String = sites
        .iter()
        .map(|(proc, op, var)| format!("  {proc}: {op} {var}\n"))
        .collect();
    let json: Vec<String> = sites
        .iter()
        .map(|(proc, op, var)| {
            format!(
                "{{\"proc\":{},\"op\":{},\"var\":{}}}",
                string(proc),
                string(op),
                string(var)
            )
        })
        .collect();
    with(
        match sites.is_empty() {
            true => format!("{empty}\n"),
            false => format!("{title} ({}):\n{lines}", sites.len()),
        },
        None,
        format!(
            ",\"count\":{},\"opt\":{},\"sites\":[{}]",
            sites.len(),
            limits.opt,
            json.join(",")
        ),
    )
}

#[doc = "`:parks`: every `park`, `parkz`, `wake` and `wakez` of the session."]
pub(super) fn parks(defs: &Defs, limits: Limits) -> Result<Reply, String> {
    flag_sites(defs, limits, "parks", "no park/wake sites", |op| match op {
        FlagOp::Park { z: false } => Some("park"),
        FlagOp::Park { z: true } => Some("parkz"),
        FlagOp::Wake { z: false } => Some("wake"),
        FlagOp::Wake { z: true } => Some("wakez"),
        _ => None,
    })
}

#[doc = "`:ios`: every I/O horizon of the session and every inverse of one."]
pub(super) fn ios(defs: &Defs, limits: Limits) -> Result<Reply, String> {
    flag_sites(defs, limits, "ios", "no I/O sites", |op| match op {
        FlagOp::InExch => Some("in_exch"),
        FlagOp::InEnd => Some("in_end"),
        FlagOp::OutCommit => Some("out_commit"),
        FlagOp::UnInExch => Some("un_in_exch"),
        FlagOp::UnInEnd => Some("un_in_end"),
        FlagOp::UnOutCommit => Some("un_out_commit"),
        _ => None,
    })
}

type ProcTarget<'a> = (Module, Option<HashMap<String, String>>, Option<&'a str>);

#[doc = "The session's module, optional host label map, and optional `[PROC]` of procedure-filtered audits: more than one argument is refused before the session compiles, and a name must be one `:procs` lists."]
fn proc_target<'a>(
    cmd: &str,
    defs: &Defs,
    limits: Limits,
    rest: &'a str,
    need_layout: bool,
) -> Result<ProcTarget<'a>, String> {
    let args: Vec<&str> = rest.split_whitespace().collect();
    if args.len() > 1 {
        return Err(format!("expected :{cmd} [PROC]"));
    }
    let (built, module) = match need_layout {
        true => session_with_layout(defs, limits.opt)?,
        false => session(defs, limits.opt)?,
    };
    let target = args.first().copied();
    match target.filter(|t| !procedures(defs, &module).iter().any(|p| p == t)) {
        Some(name) => Err(format!("unknown procedure `{name}`")),
        None => Ok((
            module,
            need_layout
                .then(|| label_map(built.layout.as_ref()))
                .flatten(),
            target,
        )),
    }
}

#[doc = "The reply of `:calls`, `:branches`, `:mems`, and `:swaps`: the sites as `(line, JSON)` pairs under a title that names the target, which `scope` joins to the noun."]
fn audit(
    scope: &str,
    target: Option<&str>,
    opt: bool,
    sites: &[(String, String)],
) -> Result<Reply, String> {
    let noun = scope.split(' ').next().unwrap_or(scope);
    let lines: String = sites.iter().map(|(line, _)| line.as_str()).collect();
    let json: Vec<&str> = sites.iter().map(|(_, json)| json.as_str()).collect();
    let text = match (sites.len(), target) {
        (0, Some(name)) => format!("no {scope} {name}\n"),
        (0, None) => format!("no {noun}\n"),
        (n, Some(name)) => format!("{scope} {name} ({n}):\n{lines}"),
        (n, None) => format!("{noun} ({n}):\n{lines}"),
    };
    with(
        text,
        None,
        format!(
            ",\"target\":{},\"count\":{},\"opt\":{opt},\"sites\":[{}]",
            target.map_or("null".into(), string),
            sites.len(),
            json.join(",")
        ),
    )
}

#[doc = "`:calls [PROC]`: every `call` and `uncall` of the session, by calling procedure in the order of `:procs` and then in block and instruction order, or only those whose callee is `PROC`; nothing is changed."]
pub(super) fn calls(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    let (module, _, target) = proc_target("calls", defs, limits, rest, false)?;
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(String, String)> = Vec::new();
    for p in procs.into_iter().chain(&module.procs) {
        for instr in p.blocks.iter().flat_map(|b| &b.body) {
            let Instr::Call { dir, proc, .. } = instr else {
                continue;
            };
            let callee = module.procs.get(*proc).map_or("?", |c| c.name.as_str());
            let op = match dir {
                Dir::Forward => "call",
                Dir::Backward => "uncall",
            };
            if target.is_none_or(|t| callee == t) {
                sites.push((
                    format!("  {}: {op} {callee}\n", p.name),
                    format!(
                        "{{\"proc\":{},\"op\":{},\"callee\":{}}}",
                        string(&p.name),
                        string(op),
                        string(callee)
                    ),
                ));
            }
        }
    }
    audit("calls to", target, limits.opt, &sites)
}

#[doc = "`:branches [PROC]`: every block of the session that ends in a fork, by procedure in the order of `:procs` and then in block order, or only those of `PROC`, with its region and the labels a true and a false condition go to; nothing is changed."]
pub(super) fn branches(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    let (module, _, target) = proc_target("branches", defs, limits, rest, false)?;
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(String, String)> = Vec::new();
    let chosen = procs.into_iter().chain(&module.procs);
    for p in chosen.filter(|p| target.is_none_or(|t| p.name == t)) {
        for block in &p.blocks {
            let Link::Fork(fork) = &block.tail else {
                continue;
            };
            let kind = match fork.region {
                Region::If => "if",
                Region::Loop => "loop",
            };
            let [then_label, else_label] = fork.labels.map(|l| format!("L{}", l.0));
            sites.push((
                format!("  {}: {kind} -> {then_label}, {else_label}\n", p.name),
                format!(
                    "{{\"proc\":{},\"kind\":{},\"then\":{},\"else\":{}}}",
                    string(&p.name),
                    string(kind),
                    string(&then_label),
                    string(&else_label)
                ),
            ));
        }
    }
    audit("branches in", target, limits.opt, &sites)
}

#[doc = "`:mems [PROC]`: every R-MIR memory exchange or XOR instruction of the session, by procedure in the order of `:procs` and then in block and instruction order, or only those of `PROC`; nothing is changed."]
pub(super) fn mems(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    let (module, labels, target) = proc_target("mems", defs, limits, rest, true)?;
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(String, String)> = Vec::new();
    let chosen = procs.into_iter().chain(&module.procs);
    for p in chosen.filter(|p| target.is_none_or(|t| p.name == t)) {
        walk_slots(p, |instr, slot| {
            let Instr::Mem { op, src, .. } = instr else {
                return;
            };
            let op = match op {
                MemOp::Exch => "exch",
                MemOp::Xor => "xor",
            };
            let var = slot_name(slot, &module.vars, labels.as_ref(), *src);
            sites.push((
                format!("  {}: {op} {var}\n", p.name),
                format!(
                    "{{\"proc\":{},\"op\":{},\"var\":{}}}",
                    string(&p.name),
                    string(op),
                    string(&var)
                ),
            ));
        });
    }
    audit("mems in", target, limits.opt, &sites)
}

#[doc = "`:swaps [PROC]`: every R-MIR swap instruction of the session, by procedure in the order of `:procs` and then in block and instruction order, or only those of `PROC`; nothing is changed."]
pub(super) fn swaps(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    let (module, labels, target) = proc_target("swaps", defs, limits, rest, true)?;
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(String, String)> = Vec::new();
    let chosen = procs.into_iter().chain(&module.procs);
    for p in chosen.filter(|p| target.is_none_or(|t| p.name == t)) {
        walk_slots(p, |instr, slot| {
            let Instr::Swap { src, .. } = instr else {
                return;
            };
            let left = slot_name(slot, &module.vars, labels.as_ref(), src.0);
            let right = slot_name(slot, &module.vars, labels.as_ref(), src.1);
            sites.push((
                format!("  {}: swap {left}, {right}\n", p.name),
                format!(
                    "{{\"proc\":{},\"left\":{},\"right\":{}}}",
                    string(&p.name),
                    string(&left),
                    string(&right)
                ),
            ));
        });
    }
    audit("swaps in", target, limits.opt, &sites)
}

fn flag_audit(
    defs: &Defs,
    limits: Limits,
    cmd: &str,
    scope: &str,
    rest: &str,
    op_name: fn(FlagOp) -> Option<&'static str>,
) -> Result<Reply, String> {
    let (module, labels, target) = proc_target(cmd, defs, limits, rest, true)?;
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(String, String)> = Vec::new();
    let chosen = procs.into_iter().chain(&module.procs);
    for p in chosen.filter(|p| target.is_none_or(|t| p.name == t)) {
        walk_slots(p, |instr, slot| {
            let Instr::Flag { op, src, .. } = instr else {
                return;
            };
            let Some(op) = op_name(*op) else {
                return;
            };
            let var = slot_name(slot, &module.vars, labels.as_ref(), *src);
            sites.push((
                format!("  {}: {op} {var}\n", p.name),
                format!(
                    "{{\"proc\":{},\"op\":{},\"var\":{}}}",
                    string(&p.name),
                    string(op),
                    string(&var)
                ),
            ));
        });
    }
    audit(scope, target, limits.opt, &sites)
}

#[doc = "`:burns [PROC]`: every lowered R-MIR burn or unburn instruction of the session, by procedure in the order of `:procs` and then in block and instruction order, or only those of `PROC`; nothing is changed."]
pub(super) fn burns(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    flag_audit(defs, limits, "burns", "burns in", rest, |op| match op {
        FlagOp::Burn => Some("burn"),
        FlagOp::Unburn => Some("unburn"),
        _ => None,
    })
}

#[doc = "`:horizons [PROC]`: every lowered irreversible R-MIR horizon instruction (`burn`, `unburn`, `in_exch`, `out_commit`, `un_in_exch`, `un_out_commit`) of the session, by procedure in the order of `:procs` and then in block and instruction order, or only those of `PROC`; nothing is changed."]
pub(super) fn horizons(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    flag_audit(
        defs,
        limits,
        "horizons",
        "horizons in",
        rest,
        |op| match op {
            FlagOp::Burn => Some("burn"),
            FlagOp::Unburn => Some("unburn"),
            FlagOp::InExch => Some("in_exch"),
            FlagOp::InEnd => Some("in_end"),
            FlagOp::OutCommit => Some("out_commit"),
            FlagOp::UnInExch => Some("un_in_exch"),
            FlagOp::UnInEnd => Some("un_in_end"),
            FlagOp::UnOutCommit => Some("un_out_commit"),
            _ => None,
        },
    )
}

#[doc = "`:ins [PROC]`: every lowered R-MIR input instruction (`in_exch`, `in_end`, `un_in_exch`, `un_in_end`) of the session, by procedure in the order of `:procs` and then in block and instruction order, or only those of `PROC`; nothing is changed."]
pub(super) fn ins(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    flag_audit(defs, limits, "ins", "ins in", rest, |op| match op {
        FlagOp::InExch => Some("in_exch"),
        FlagOp::InEnd => Some("in_end"),
        FlagOp::UnInExch => Some("un_in_exch"),
        FlagOp::UnInEnd => Some("un_in_end"),
        _ => None,
    })
}

#[doc = "`:outs [PROC]`: every lowered R-MIR output instruction (`out_commit`, `un_out_commit`) of the session, by procedure in the order of `:procs` and then in block and instruction order, or only those of `PROC`; nothing is changed."]
pub(super) fn outs(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    flag_audit(defs, limits, "outs", "outs in", rest, |op| match op {
        FlagOp::OutCommit => Some("out_commit"),
        FlagOp::UnOutCommit => Some("un_out_commit"),
        _ => None,
    })
}

#[doc = "`:updates [PROC]`: every R-MIR arithmetic or rotate update instruction of the session, by procedure in the order of `:procs` and then in block and instruction order, or only those of `PROC`; nothing is changed."]
pub(super) fn updates(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    let (module, labels, target) = proc_target("updates", defs, limits, rest, true)?;
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(String, String)> = Vec::new();
    let chosen = procs.into_iter().chain(&module.procs);
    for p in chosen.filter(|p| target.is_none_or(|t| p.name == t)) {
        walk_slots(p, |instr, slot| {
            let Instr::Update { op, src, .. } = instr else {
                return;
            };
            let op = match op {
                UpdateOp::Add => "add",
                UpdateOp::Sub => "sub",
                UpdateOp::Xor => "xor",
                UpdateOp::Rotl => "rotl",
                UpdateOp::Rotr => "rotr",
            };
            let var = slot_name(slot, &module.vars, labels.as_ref(), *src);
            sites.push((
                format!("  {}: {op} {var}\n", p.name),
                format!(
                    "{{\"proc\":{},\"op\":{},\"var\":{}}}",
                    string(&p.name),
                    string(op),
                    string(&var)
                ),
            ));
        });
    }
    audit("updates in", target, limits.opt, &sites)
}
