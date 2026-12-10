use super::{
    cmd::{ClearTarget, Nav},
    engine::Session,
    render::View,
    watch,
};
use crate::run_trace::direction;
use recant_mir::interp::{Cell, TraceDelta, TraceEvent};
use recant_syntax::render::string;

pub(super) struct Reply {
    pub text: String,
    pub audit: Option<String>,
}

impl From<String> for Reply {
    fn from(text: String) -> Self {
        Self { text, audit: None }
    }
}

pub(super) fn reply(text: String, command: &str, fields: String) -> Reply {
    Reply {
        text,
        audit: Some(format!("{{\"command\":{},{fields}}}", string(command))),
    }
}

fn is_burn(op: &str) -> bool {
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

fn is_park(op: &str) -> bool {
    park_kind(op).is_some()
}

fn io_kind(op: &str) -> Option<&'static str> {
    match op {
        "flag InExch" | "flag UnInExch" => Some("in"),
        "flag OutCommit" | "flag UnOutCommit" => Some("out"),
        _ => None,
    }
}

fn is_io(op: &str) -> bool {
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

pub(super) fn mark(nav: Nav, op: &str) -> Option<&'static str> {
    match nav {
        Nav::Burn | Nav::Rburn => is_burn(op).then_some("burn"),
        Nav::Park | Nav::Rpark => park_kind(op),
        Nav::Io | Nav::Rio => io_kind(op),
        Nav::Branch | Nav::Rbranch => is_branch(op).then_some("branch"),
        Nav::Call | Nav::Rcall => call_kind(op),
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

fn event_json(view: &View<'_>, i: usize, e: &TraceEvent, deltas: &[&TraceDelta]) -> String {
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

fn events(s: &Session, view: &View<'_>, command: &str, keep: fn(&str) -> bool) -> Reply {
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
        0 if command == "burns" => "no burns\n".into(),
        0 if command == "parks" => "no park/wake events\n".into(),
        0 => "no I/O events\n".into(),
        n => format!("{command} ({n}):\n{text}"),
    };
    let fields = format!("\"count\":{},\"events\":[{}]", json.len(), json.join(","));
    reply(text, command, fields)
}

pub(super) fn burns(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "burns", is_burn)
}

pub(super) fn parks(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "parks", is_park)
}

pub(super) fn ios(s: &Session, view: &View<'_>) -> Reply {
    events(s, view, "ios", is_io)
}

pub(super) fn flags(s: &Session, view: &View<'_>, target: Option<&str>) -> Result<Reply, String> {
    let resolved = target.map(|t| watch::target(s, view.host, t)).transpose()?;
    let mut text = String::from("flags:\n");
    let mut json = Vec::new();
    for (name, cell) in s.names.iter().zip(&s.state.vars) {
        if resolved.as_ref().is_some_and(|(_, t)| !t.contains(name)) {
            continue;
        }
        let flag = park_name(park_flag(cell));
        text += &format!("  {name}: {flag}\n");
        json.push(format!(
            "{{\"name\":{},\"flag\":{}}}",
            string(name),
            string(flag)
        ));
    }
    let canonical = resolved.as_ref().map(|(n, _)| n.as_str());
    if json.is_empty() {
        match canonical {
            Some(n) => return Err(format!("target `{n}` has no park flags")),
            None => text = "no variables\n".into(),
        }
    }
    let fields = format!(
        "\"target\":{},\"vars\":[{}]",
        canonical.map_or("null".into(), string),
        json.join(",")
    );
    Ok(reply(text, "flags", fields))
}

pub(super) fn history(s: &Session, view: &View<'_>, target: Option<&str>) -> Result<Reply, String> {
    let resolved = target.map(|t| watch::target(s, view.host, t)).transpose()?;
    let mut text = String::new();
    let mut json = Vec::new();
    for (i, e) in s.report.events.iter().enumerate() {
        let deltas: Vec<_> = e
            .deltas
            .iter()
            .filter(|d| {
                resolved
                    .as_ref()
                    .is_none_or(|(_, t)| watch::touched(t, &d.target))
            })
            .collect();
        if deltas.is_empty() {
            continue;
        }
        for d in &deltas {
            text += &format!(
                "  step {}: {}: {} -> {} ({} {})\n",
                i + 1,
                d.target,
                d.before,
                d.after,
                e.proc,
                view.location(Some(e.site))
            );
        }
        json.push(event_json(view, i, e, &deltas));
    }
    let name = resolved.as_ref().map(|(n, _)| n.as_str());
    let text = match (json.len(), name) {
        (0, Some(n)) => format!("no history for {n}\n"),
        (0, None) => "no history\n".into(),
        (n, Some(t)) => format!("history {t} ({n} events):\n{text}"),
        (n, None) => format!("history ({n} events):\n{text}"),
    };
    let fields = format!(
        "\"target\":{},\"count\":{},\"events\":[{}]",
        name.map_or("null".into(), string),
        json.len(),
        json.join(",")
    );
    Ok(reply(text, "history", fields))
}

fn park_flag(c: &Cell) -> u32 {
    c.park.map_or(0, |z| if z { 2 } else { 1 })
}

fn park_name(flag: u32) -> &'static str {
    ["live", "peak", "NullZero"][flag as usize]
}

pub(super) fn diff(s: &Session, from: usize, to: Option<usize>) -> Result<Reply, String> {
    let to = to.unwrap_or(s.cursor);
    let (a, b) = (s.state_at(from)?, s.state_at(to)?);
    let mut text = format!("diff step {from} -> step {to}\n");
    let mut vars = Vec::new();
    for (name, (x, y)) in s.names.iter().zip(a.vars.iter().zip(&b.vars)) {
        let (px, py) = (park_flag(x), park_flag(y));
        if x.w == y.w && px == py {
            continue;
        }
        text += &format!("  {name}: {} -> {}", x.w, y.w);
        if px != py {
            text += &format!(" (park {} -> {})", park_name(px), park_name(py));
        }
        text += "\n";
        vars.push(format!(
            "{{\"name\":{},\"before\":{},\"after\":{},\"park_before\":{px},\"park_after\":{py}}}",
            string(name),
            x.w,
            y.w
        ));
    }
    let mut memory = Vec::new();
    for (addr, (x, y)) in a.mem.iter().zip(&b.mem).enumerate() {
        if x != y {
            text += &format!("  m[{addr}]: {x} -> {y}\n");
            memory.push(format!("{{\"addr\":{addr},\"before\":{x},\"after\":{y}}}"));
        }
    }
    if vars.is_empty() && memory.is_empty() {
        text += "no differences\n";
    }
    let fields = format!(
        "\"from\":{from},\"to\":{to},\"vars\":[{}],\"memory\":[{}]",
        vars.join(","),
        memory.join(",")
    );
    Ok(reply(text, "diff", fields))
}

pub(super) fn marks(s: &Session) -> Reply {
    let mut text = String::from("marks:\n");
    let mut json = Vec::new();
    for (name, step) in &s.marks {
        text += &format!("  {name}: step {step}\n");
        json.push(format!("{{\"name\":{},\"step\":{step}}}", string(name)));
    }
    reply(text, "marks", format!("\"marks\":[{}]", json.join(",")))
}

pub(super) fn stats(s: &Session) -> Reply {
    let count = |keep: fn(&str) -> bool| s.report.events.iter().filter(|e| keep(&e.op)).count();
    let max_depth = s
        .report
        .frames
        .iter()
        .filter_map(|f| f.last().map(|f| f.depth))
        .max()
        .unwrap_or(0);
    let rows = [
        ("cursor", s.cursor.to_string()),
        ("events", s.report.events.len().to_string()),
        ("executed", s.report.steps.to_string()),
        ("truncated", s.report.truncated.to_string()),
        ("burns", count(is_burn).to_string()),
        ("parks", count(is_park).to_string()),
        ("io", count(is_io).to_string()),
        ("max_depth", max_depth.to_string()),
        ("breaks", s.breaks.len().to_string()),
        ("watches", s.watches.len().to_string()),
    ];
    let text = rows
        .iter()
        .map(|(k, v)| format!("{k:<10} {v}\n"))
        .collect::<String>();
    let fields = rows
        .iter()
        .map(|(k, v)| format!("\"{k}\":{v}"))
        .collect::<Vec<_>>()
        .join(",");
    reply(text, "stats", fields)
}

pub(super) fn procs(s: &Session) -> Reply {
    let text = match s.procedures.len() {
        0 => "no procedures\n".into(),
        n => s
            .procedures
            .iter()
            .fold(format!("procedures ({n}):\n"), |out, p| {
                out + "  " + p + "\n"
            }),
    };
    let names: Vec<_> = s.procedures.iter().map(|p| string(p)).collect();
    let fields = format!(
        "\"count\":{},\"procedures\":[{}]",
        names.len(),
        names.join(",")
    );
    reply(text, "procs", fields)
}

pub(super) fn cleared(n: usize, noun: &str) -> String {
    match n {
        1 => format!("1 {noun}"),
        n => format!("{n} {noun}s"),
    }
}

pub(super) fn clear(s: &mut Session, target: ClearTarget) -> Reply {
    let all = matches!(target, ClearTarget::All);
    let mut counts = [0; 4];
    if all || matches!(target, ClearTarget::Breaks) {
        counts[0] = std::mem::take(&mut s.breaks).len();
    }
    if all || matches!(target, ClearTarget::Watches) {
        counts[1] = std::mem::take(&mut s.watches).len();
    }
    if all || matches!(target, ClearTarget::Displays) {
        counts[2] = std::mem::take(&mut s.displays).len();
    }
    if all || matches!(target, ClearTarget::Marks) {
        counts[3] = std::mem::take(&mut s.marks).len();
    }
    let [breaks, watches, displays, marks] = counts;
    let (name, text) = match target {
        ClearTarget::Breaks => ("breaks", cleared(breaks, "breakpoint")),
        ClearTarget::Watches => ("watches", cleared(watches, "watchpoint")),
        ClearTarget::Displays => ("displays", cleared(displays, "display")),
        ClearTarget::Marks => ("marks", cleared(marks, "mark")),
        ClearTarget::All => (
            "all",
            format!(
                "{}, {}, {}, {}",
                cleared(breaks, "breakpoint"),
                cleared(watches, "watchpoint"),
                cleared(displays, "display"),
                cleared(marks, "mark")
            ),
        ),
    };
    let fields = format!(
        "\"target\":\"{name}\",\"breaks\":{breaks},\"watches\":{watches},\"displays\":{displays},\"marks\":{marks}"
    );
    reply(format!("cleared {text}\n"), "clear", fields)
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
