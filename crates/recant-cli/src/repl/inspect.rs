use super::check::Built;
use super::engine::{self, Runner};
use super::exec::{self, Limits, Store};
use super::input::head;
use super::session::{Defs, Section};
use super::{Reply, check, render};
use crate::build_stats::{FAMILIES, Stats};
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module, Region, Value};
use recant_mir::wf;
use recant_syntax::const_typed::ConstShape;
use recant_syntax::render::string;
use std::collections::HashMap;

pub(super) fn with(text: String, value: Option<String>, fields: String) -> Result<Reply, String> {
    Ok(Reply {
        text,
        value,
        fields,
    })
}

pub(super) fn shape(s: &ConstShape) -> String {
    match s {
        ConstShape::Scalar(t) => format!("{t:?}").to_lowercase(),
        ConstShape::Array(e, n) => format!("[{}; {n}]", shape(e)),
        ConstShape::Tuple(es) => {
            let items: Vec<String> = es.iter().map(shape).collect();
            let comma = if es.len() == 1 { "," } else { "" };
            format!("({}{comma})", items.join(", "))
        }
        ConstShape::Struct(n, _) | ConstShape::Enum(n) => n.clone(),
    }
}

fn declared(defs: &Defs, name: &str) -> Option<String> {
    defs.entries
        .iter()
        .filter(|e| e.section == Section::Decl && e.key.as_deref() == Some(name))
        .find_map(|e| {
            let h = head(&e.text);
            let trimmed = h.trim();
            let (secret, rest) = match trimmed
                .strip_prefix("secret")
                .filter(|r| r.starts_with(char::is_whitespace))
            {
                Some(r) => (true, r.trim_start()),
                None => (false, trimmed),
            };
            let rest = rest.strip_prefix(name)?.trim_start().strip_prefix(':')?;
            let ty = rest.trim().trim_end_matches(';').trim();
            if rest.starts_with(':') || ty.is_empty() {
                return None;
            }
            Some(if secret {
                format!("secret {ty}")
            } else {
                ty.to_owned()
            })
        })
}

pub(super) fn type_of(defs: &Defs, expr: &str) -> Result<Reply, String> {
    if expr.is_empty() {
        return Err(":type needs an expression or variable".into());
    }
    let field = |ty: &str| format!(",\"type\":{}", string(ty));
    match check::typed(defs, expr) {
        Ok((value, Some(s))) => {
            let ty = shape(&s);
            with(format!("{ty} = {value}\n"), Some(value), field(&ty))
        }
        Ok((value, None)) => Err(format!(
            "`{expr}` is {value}, which has no host-visible type"
        )),
        Err(e) => match declared(defs, expr) {
            Some(ty) => with(format!("{expr}: {ty}\n"), None, field(&ty)),
            None => Err(e),
        },
    }
}

pub(super) fn session(defs: &Defs, opt: bool) -> Result<(Built, Module), String> {
    let built = check::defs(defs)?;
    let module = match opt {
        true => crate::certify::optimized(&built.module),
        false => built.module.clone(),
    };
    Ok((built, module))
}

fn procedures(defs: &Defs, module: &Module) -> Vec<String> {
    let main = defs.has_main().then(|| module.main.name.clone());
    main.into_iter()
        .chain(module.procs.iter().map(|p| p.name.clone()))
        .collect()
}

#[doc = "The compiled procedures of `:procs`: `fn main` first when the session defines it (the stub an empty session compiles with is not one), then every other lowered procedure under its R-MIR name; nothing is changed."]
pub(super) fn procs(defs: &Defs, opt: bool) -> Result<Reply, String> {
    let (_, module) = session(defs, opt)?;
    let names = procedures(defs, &module);
    let text = match names.is_empty() {
        true => "no procedures\n".into(),
        false => {
            let lines: String = names.iter().map(|n| format!("  {n}\n")).collect();
            format!("procedures ({}):\n{lines}", names.len())
        }
    };
    let json: Vec<String> = names.iter().map(|n| string(n)).collect();
    with(
        text,
        None,
        format!(
            ",\"count\":{},\"procedures\":[{}]",
            names.len(),
            json.join(",")
        ),
    )
}

#[doc = "The summary of `:check`: the session checks, and its counts of procedures (as `:procs` lists them), store variables (compiler scratch left out) and data memory words, and its burns and unburns as `:zero-burn` counts them; nothing is changed."]
pub(super) fn check_session(defs: &Defs, limits: Limits) -> Result<Reply, String> {
    let (built, module) = session(defs, limits.opt)?;
    let report = crate::zero_burn::scan(&module, None, &defs.source(None, None), &built.origins);
    let procs = procedures(defs, &module).len();
    let vars = module.vars.iter().filter(|n| !exec::hidden(n)).count();
    let (memory_words, burns) = (built.msize(), report.burns);
    let zero_burn = burns == 0;
    let zb = if zero_burn { "yes" } else { "no" };
    let burn_noun = if burns == 1 { "burn" } else { "burns" };
    with(
        format!(
            "check ok: {procs} procedures, {vars} vars, {memory_words} memory words, \
             zero-burn {zb} ({burns} {burn_noun})\n"
        ),
        None,
        format!(
            ",\"procedures\":{procs},\"vars\":{vars},\"memory_words\":{memory_words},\
             \"burns\":{burns},\"zero_burn\":{zero_burn},\"opt\":{}",
            limits.opt
        ),
    )
}

#[doc = "The flag sites of `:parks` and `:ios`: every flag instruction `op_name` names, by procedure in the order of `:procs` and then in block and instruction order, with the store variable it acts on. An instruction names SSA values, so each block follows its values from its head, which passes one per store variable in store order; nothing is changed."]
fn flag_sites(
    defs: &Defs,
    limits: Limits,
    title: &str,
    empty: &str,
    op_name: fn(FlagOp) -> Option<&'static str>,
) -> Result<Reply, String> {
    let (_, module) = session(defs, limits.opt)?;
    let procs = defs.has_main().then_some(&module.main);
    let mut sites: Vec<(&str, &str, String)> = Vec::new();
    for p in procs.into_iter().chain(&module.procs) {
        for block in &p.blocks {
            let head = block.head.values().iter().enumerate();
            let mut slot: HashMap<Value, usize> = head.map(|(i, v)| (*v, i)).collect();
            let carry = |slot: &mut HashMap<Value, usize>, dst: Value, src: Value| {
                let at = slot.get(&src).copied();
                slot.extend(at.map(|i| (dst, i)));
                at
            };
            for instr in &block.body {
                match instr {
                    Instr::Update { dst, src, .. } | Instr::Mem { dst, src, .. } => {
                        carry(&mut slot, *dst, *src);
                    }
                    Instr::Swap { dst, src } => {
                        carry(&mut slot, dst.0, src.0);
                        carry(&mut slot, dst.1, src.1);
                    }
                    Instr::Call { results, .. } => {
                        slot = results.iter().enumerate().map(|(i, v)| (*v, i)).collect();
                    }
                    Instr::Flag { op, dst, src } => {
                        let name = carry(&mut slot, *dst, *src).and_then(|i| module.vars.get(i));
                        let var = name.map_or_else(|| format!("%{}", src.0), |n| render::label(n));
                        sites.extend(op_name(*op).map(|op| (p.name.as_str(), op, var)));
                    }
                }
            }
        }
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
        FlagOp::OutCommit => Some("out_commit"),
        FlagOp::UnInExch => Some("un_in_exch"),
        FlagOp::UnOutCommit => Some("un_out_commit"),
        _ => None,
    })
}

#[doc = "The session's module and the optional `[PROC]` of `:calls` and `:branches`: more than one argument is refused before the session compiles, and a name must be one `:procs` lists."]
fn proc_target<'a>(
    cmd: &str,
    defs: &Defs,
    limits: Limits,
    rest: &'a str,
) -> Result<(Module, Option<&'a str>), String> {
    let args: Vec<&str> = rest.split_whitespace().collect();
    if args.len() > 1 {
        return Err(format!("expected :{cmd} [PROC]"));
    }
    let (_, module) = session(defs, limits.opt)?;
    let target = args.first().copied();
    match target.filter(|t| !procedures(defs, &module).iter().any(|p| p == t)) {
        Some(name) => Err(format!("unknown procedure `{name}`")),
        None => Ok((module, target)),
    }
}

#[doc = "The reply of `:calls` and `:branches`: the sites as `(line, JSON)` pairs under a title that names the target, which `scope` (`calls to`, `branches in`) joins to the noun."]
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
    let (module, target) = proc_target("calls", defs, limits, rest)?;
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
    let (module, target) = proc_target("branches", defs, limits, rest)?;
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

fn well_formed(m: &Module) -> Result<wf::Checked<'_>, String> {
    wf::check(m).map_err(|_| "the lowered R-MIR is not well formed (a compiler bug)".to_string())
}

pub(super) fn mir(defs: &Defs, limits: Limits, arg: &str) -> Result<Reply, String> {
    let (built, m) = session(defs, limits.opt)?;
    let mode =
        |name: &str, json: String| format!(",\"mode\":\"{name}\",\"{name}\":{}", json.trim_end());
    match arg {
        "" => with(recant_mir::print::print(&m), None, String::new()),
        "invert" => {
            let inv = recant_mir::invert::module(&m);
            well_formed(&inv)?;
            with(
                recant_mir::print::print(&inv),
                None,
                ",\"mode\":\"invert\"".into(),
            )
        }
        "stats" => {
            let memory = Some(built.msize());
            let json = crate::mir_stats::stats(&m, None, limits.opt, memory, true);
            let text = crate::mir_stats::stats(&m, None, limits.opt, memory, false);
            with(text, None, mode("stats", json))
        }
        "callgraph" => {
            let json = crate::mir_stats::callgraph(&m, None, limits.opt, false, true);
            let text = crate::mir_stats::callgraph(&m, None, limits.opt, false, false);
            with(text, None, mode("callgraph", json))
        }
        _ => Err(":mir expects invert, stats or callgraph".into()),
    }
}

pub(super) fn asm(defs: &Defs, limits: Limits, arg: &str) -> Result<Reply, String> {
    if !arg.is_empty() && arg != "stats" {
        return Err(":asm expects stats".into());
    }
    let (built, module) = session(defs, limits.opt)?;
    let b = engine::compile(&well_formed(&module)?, built.msize())?;
    let ancillas = b.layout.temp_slots();
    let s = Stats::of(&b);
    if arg.is_empty() {
        return with(
            format!(
                "; PISA-T: {} code words, {ancillas} ancillas, {} spills\n{}",
                s.instructions, s.spills, b.asm
            ),
            None,
            format!(
                ",\"code_words\":{},\"ancillas\":{ancillas},\"spills\":{}",
                s.instructions, s.spills
            ),
        );
    }
    let msize = built.msize();
    let fams: Vec<(&str, usize)> = FAMILIES.iter().copied().zip(s.families).collect();
    let human: Vec<String> = fams.iter().map(|(n, c)| format!("{n} {c}")).collect();
    let json: Vec<String> = fams.iter().map(|(n, c)| format!("\"{n}\":{c}")).collect();
    let zero = if s.burns() == 0 { "yes" } else { "no" };
    with(
        format!(
            "PISA-T stats: {} code words, {} vars ({} registers, {} spills), {ancillas} ancillas, msize {msize}\n\
             families: {}\nzero-burn: {zero} ({} burn instructions)\n",
            s.instructions,
            s.vars,
            s.registers,
            s.spills,
            human.join(", "),
            s.burns()
        ),
        None,
        format!(
            ",\"code_words\":{},\"vars\":{},\"registers\":{},\"spills\":{},\"ancillas\":{ancillas},\"msize\":{msize},\"burn_instructions\":{},\"zero_burn\":{},\"families\":{{{}}}",
            s.instructions,
            s.vars,
            s.registers,
            s.spills,
            s.burns(),
            s.burns() == 0,
            json.join(",")
        ),
    )
}

pub(super) fn engine(limits: &mut Limits, arg: &str) -> Result<Reply, String> {
    if !arg.is_empty() {
        limits.engine = engine::parse(arg).ok_or(":engine expects mir or emu")?;
    }
    let name = engine::name(limits.engine);
    with(
        format!("engine: {name}\n"),
        None,
        format!(",\"engine\":\"{name}\""),
    )
}

pub(super) fn roundtrip(
    defs: &Defs,
    store: &Store,
    stmt: Option<&str>,
    limits: Limits,
) -> Result<Reply, String> {
    let p = exec::prepare(defs, stmt, limits.opt)?;
    let checked = p.checked()?;
    let runner = Runner::new(&checked, p.built.msize(), limits)?;
    let start = p.flat(store);
    let fwd = runner
        .go(&start, Dir::Forward)
        .map_err(|e| format!("roundtrip: the forward run failed: {e}"))?;
    let (back, why) = match runner.go(&fwd.words, Dir::Backward) {
        Ok(b) if b.words == start => (Some(b.steps), None),
        Ok(b) => (
            Some(b.steps),
            Some("the backward run did not restore the start store".to_string()),
        ),
        Err(e) => (None, Some(format!("the backward run failed: {e}"))),
    };
    let (name, unit) = (engine::name(limits.engine), engine::unit(limits.engine));
    let backward = back.map_or("stopped".into(), |n| format!("{n} {unit}"));
    let verdict = if why.is_none() { "PASS" } else { "FAIL" };
    let mut text = format!(
        "roundtrip {verdict} ({name}, forward {} {unit}, backward {backward}, burns {})",
        fwd.steps, fwd.burns
    );
    text += &why.as_ref().map_or(String::new(), |w| format!(": {w}"));
    text += "\n";
    text += &render::diff(store, &p.unflat(store, &fwd.words));
    text += &render::output(&fwd.output);
    let output: Vec<String> = fwd.output.iter().map(u32::to_string).collect();
    let fields = format!(
        ",\"engine\":\"{name}\",\"forward_steps\":{},\"backward_steps\":{},\"burns\":{},\"roundtrip_ok\":{},\"reason\":{},\"output\":[{}]",
        fwd.steps,
        back.map_or("null".into(), |n| n.to_string()),
        fwd.burns,
        why.is_none(),
        why.as_deref().map_or("null".into(), string),
        output.join(",")
    );
    with(text, None, fields)
}
