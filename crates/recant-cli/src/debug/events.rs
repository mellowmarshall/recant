#![doc = "Trace-event predicates, navigation stop marks, and read-only event audits for `recant debug`."]

use super::{
    audit::{Reply, reply},
    cmd_types::Nav,
    engine::Session,
    render::View,
};
use crate::run_trace::direction;
use recant_mir::interp::{TraceDelta, TraceEvent};
use recant_syntax::render::string;

pub(super) fn is_burn(op: &str) -> bool {
    matches!(op, "flag Burn" | "flag Unburn")
}

fn park_kind(op: &str) -> Option<&'static str> {
    if op.starts_with("flag Park {") {
        Some("park")
    } else if op.starts_with("flag Wake {") {
        Some("wake")
    } else {
        None
    }
}

pub(super) fn is_park(op: &str) -> bool {
    park_kind(op).is_some()
}

fn io_kind(op: &str) -> Option<&'static str> {
    match op {
        "flag InExch" | "flag UnInExch" | "flag InEnd" | "flag UnInEnd" => Some("in"),
        "flag OutCommit" | "flag UnOutCommit" => Some("out"),
        _ => None,
    }
}

pub(super) fn is_io(op: &str) -> bool {
    io_kind(op).is_some()
}

fn is_branch(op: &str) -> bool {
    op == "branch"
}

fn call_kind(op: &str) -> Option<&'static str> {
    match op {
        "call" => Some("call"),
        "uncall" => Some("uncall"),
        _ => None,
    }
}

fn is_memory(op: &str) -> bool {
    op.starts_with("mem ")
}

fn is_swap(op: &str) -> bool {
    op == "swap"
}

fn is_update(op: &str) -> bool {
    op.starts_with("update ")
}

fn is_in(op: &str) -> bool {
    io_kind(op) == Some("in")
}

fn is_out(op: &str) -> bool {
    io_kind(op) == Some("out")
}

fn is_return(op: &str) -> bool {
    op == "return"
}

pub(super) fn is_horizon(op: &str) -> bool {
    is_burn(op) || is_io(op)
}

pub(super) fn mark(nav: Nav, op: &str) -> Option<&'static str> {
    match nav {
        Nav::Burn | Nav::Rburn => is_burn(op).then_some("burn"),
        Nav::Park | Nav::Rpark => park_kind(op),
        Nav::Io | Nav::Rio => io_kind(op),
        Nav::Branch | Nav::Rbranch => is_branch(op).then_some("branch"),
        Nav::Call | Nav::Rcall => call_kind(op),
        Nav::Memory | Nav::Rmemory => is_memory(op).then_some("memory"),
        Nav::Swap | Nav::Rswap => is_swap(op).then_some("swap"),
        Nav::Update | Nav::Rupdate => is_update(op).then_some("update"),
        Nav::Horizon | Nav::Rhorizon => is_horizon(op).then_some("horizon"),
        Nav::In | Nav::Rin => is_in(op).then_some("in"),
        Nav::Out | Nav::Rout => is_out(op).then_some("out"),
        Nav::Return | Nav::Rreturn => is_return(op).then_some("return"),
        _ => None,
    }
}

fn delta_json(d: &TraceDelta) -> String {
    format!(
        "{{\"target\":{},\"before\":{},\"after\":{}}}",
        string(&d.target),
        d.before,
        d.after
    )
}

pub(super) fn event_json(
    view: &View<'_>,
    i: usize,
    e: &TraceEvent,
    deltas: &[&TraceDelta],
) -> String {
    let location = view
        .locations
        .at(e.site)
        .map_or("null".into(), |p| string(&format!("{}:{p}", view.file)));
    format!(
        "{{\"step\":{},\"proc\":{},\"dir\":{},\"op\":{},\"location\":{location},\"deltas\":[{}]}}",
        i + 1,
        string(&e.proc),
        string(direction(e.dir)),
        string(&e.op),
        deltas
            .iter()
            .map(|d| delta_json(d))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn events(
    s: &Session,
    view: &View<'_>,
    command: &str,
    empty: &str,
    keep: fn(&str) -> bool,
) -> Reply {
    let mut text = String::new();
    let mut json = Vec::new();
    for (i, e) in s.report.events.iter().enumerate() {
        if !keep(&e.op) {
            continue;
        }
        text += &format!(
            "  step {}: {} {} {} {}\n",
            i + 1,
            e.proc,
            direction(e.dir),
            e.op,
            view.location(Some(e.site))
        );
        for d in &e.deltas {
            text += &format!("    {}: {} -> {}\n", d.target, d.before, d.after);
        }
        json.push(event_json(view, i, e, &e.deltas.iter().collect::<Vec<_>>()));
    }
    let text = match json.len() {
        0 => empty.into(),
        n => format!("{command} ({n}):\n{text}"),
    };
    let fields = format!("\"count\":{},\"events\":[{}]", json.len(), json.join(","));
    reply(text, command, fields)
}

pub(super) fn burns(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "burns", "no burns\n", is_burn)
}

pub(super) fn parks(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "parks", "no park/wake events\n", is_park)
}

pub(super) fn ios(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "ios", "no I/O events\n", is_io)
}

pub(super) fn mems(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "mems", "no memory events\n", is_memory)
}

pub(super) fn swaps(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "swaps", "no swap events\n", is_swap)
}

pub(super) fn calls(s: &Session, view: &View<'_>, proc: Option<&str>) -> Result<Reply, String> {
    if let Some(name) = proc
        && !s.procedures.iter().any(|p| p == name)
    {
        return Err(format!("unknown procedure `{name}`"));
    }
    let mut text = String::new();
    let mut json = Vec::new();
    for (i, e) in s.report.events.iter().enumerate() {
        if !matches!(e.op.as_str(), "call" | "uncall") {
            continue;
        }
        let from = &s.report.frames[i];
        let to = &s.report.frames[i + 1];
        let callee = (to.len() > from.len()).then(|| to.last()).flatten();
        if proc.is_some_and(|name| !callee.is_some_and(|f| f.proc == name)) {
            continue;
        }
        let head = format!("  step {}: {} {} {}", i + 1, e.proc, direction(e.dir), e.op);
        let place = view.location(Some(e.site));
        text += &match callee {
            Some(f) => format!("{head} -> {} {} {place}\n", f.proc, direction(f.dir)),
            None => format!("{head} {place}\n"),
        };
        let location = view
            .locations
            .at(e.site)
            .map_or("null".into(), |p| string(&format!("{}:{p}", view.file)));
        json.push(format!(
            "{{\"step\":{},\"proc\":{},\"dir\":{},\"op\":{},\"callee\":{},\"callee_dir\":{},\"depth\":{},\"location\":{location}}}",
            i + 1,
            string(&e.proc),
            string(direction(e.dir)),
            string(&e.op),
            callee.map_or("null".into(), |f| string(&f.proc)),
            callee.map_or("null".into(), |f| string(direction(f.dir))),
            callee.map_or(e.depth, |f| f.depth)
        ));
    }
    let text = match (json.len(), proc) {
        (0, Some(name)) => format!("no calls to {name}\n"),
        (0, None) => "no calls\n".into(),
        (n, Some(name)) => format!("calls to {name} ({n}):\n{text}"),
        (n, None) => format!("calls ({n}):\n{text}"),
    };
    let fields = format!(
        "\"target\":{},\"count\":{},\"events\":[{}]",
        proc.map_or("null".into(), string),
        json.len(),
        json.join(",")
    );
    Ok(reply(text, "calls", fields))
}

pub(super) fn branches(s: &Session, view: &View<'_>, proc: Option<&str>) -> Result<Reply, String> {
    if let Some(name) = proc
        && !s.procedures.iter().any(|p| p == name)
    {
        return Err(format!("unknown procedure `{name}`"));
    }
    let mut text = String::new();
    let mut json = Vec::new();
    for (i, e) in s.report.events.iter().enumerate() {
        if !is_branch(&e.op) || proc.is_some_and(|name| e.proc != name) {
            continue;
        }
        text += &format!(
            "  step {}: {} {} branch {}\n",
            i + 1,
            e.proc,
            direction(e.dir),
            view.location(Some(e.site))
        );
        let location = view
            .locations
            .at(e.site)
            .map_or("null".into(), |p| string(&format!("{}:{p}", view.file)));
        json.push(format!(
            "{{\"step\":{},\"proc\":{},\"dir\":{},\"op\":\"branch\",\"depth\":{},\"location\":{location}}}",
            i + 1,
            string(&e.proc),
            string(direction(e.dir)),
            e.depth
        ));
    }
    let text = match (json.len(), proc) {
        (0, Some(name)) => format!("no branches in {name}\n"),
        (0, None) => "no branches\n".into(),
        (n, Some(name)) => format!("branches in {name} ({n}):\n{text}"),
        (n, None) => format!("branches ({n}):\n{text}"),
    };
    let fields = format!(
        "\"target\":{},\"count\":{},\"events\":[{}]",
        proc.map_or("null".into(), string),
        json.len(),
        json.join(",")
    );
    Ok(reply(text, "branches", fields))
}

pub(super) fn updates(s: &Session, view: &View<'_>, proc: Option<&str>) -> Result<Reply, String> {
    proc_events(s, view, proc, "updates", is_update)
}

pub(super) fn horizons(s: &Session, view: &View<'_>, proc: Option<&str>) -> Result<Reply, String> {
    proc_events(s, view, proc, "horizons", is_horizon)
}

pub(super) fn ins(s: &Session, view: &View<'_>, proc: Option<&str>) -> Result<Reply, String> {
    proc_events(s, view, proc, "ins", is_in)
}

pub(super) fn outs(s: &Session, view: &View<'_>, proc: Option<&str>) -> Result<Reply, String> {
    proc_events(s, view, proc, "outs", is_out)
}

pub(super) fn returns(s: &Session, view: &View<'_>, proc: Option<&str>) -> Result<Reply, String> {
    proc_events(s, view, proc, "returns", is_return)
}

fn proc_events(
    s: &Session,
    view: &View<'_>,
    proc: Option<&str>,
    command: &str,
    keep: fn(&str) -> bool,
) -> Result<Reply, String> {
    if let Some(name) = proc
        && !s.procedures.iter().any(|p| p == name)
    {
        return Err(format!("unknown procedure `{name}`"));
    }
    let mut text = String::new();
    let mut json = Vec::new();
    for (i, e) in s.report.events.iter().enumerate() {
        if !keep(&e.op) || proc.is_some_and(|name| e.proc != name) {
            continue;
        }
        text += &format!(
            "  step {}: {} {} {} {}\n",
            i + 1,
            e.proc,
            direction(e.dir),
            e.op,
            view.location(Some(e.site))
        );
        for d in &e.deltas {
            text += &format!("    {}: {} -> {}\n", d.target, d.before, d.after);
        }
        json.push(event_json(view, i, e, &e.deltas.iter().collect::<Vec<_>>()));
    }
    let text = match (json.len(), proc) {
        (0, Some(name)) => format!("no {command} in {name}\n"),
        (0, None) => format!("no {command}\n"),
        (n, Some(name)) => format!("{command} in {name} ({n}):\n{text}"),
        (n, None) => format!("{command} ({n}):\n{text}"),
    };
    let fields = format!(
        "\"target\":{},\"count\":{},\"events\":[{}]",
        proc.map_or("null".into(), string),
        json.len(),
        json.join(",")
    );
    Ok(reply(text, command, fields))
}
