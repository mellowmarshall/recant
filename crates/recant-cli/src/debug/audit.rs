use super::{cmd_types::ClearTarget, engine::Session, events, render::View, watch};
use recant_mir::interp::Cell;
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
        json.push(events::event_json(view, i, e, &deltas));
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
        ("burns", count(events::is_burn).to_string()),
        ("parks", count(events::is_park).to_string()),
        ("io", count(events::is_io).to_string()),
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
