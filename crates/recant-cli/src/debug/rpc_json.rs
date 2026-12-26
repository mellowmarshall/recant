#![doc = "Structured JSON-RPC response and audit serialization for `recant debug --rpc`."]

use super::{engine::Session, events, path, render::View, watch};
use crate::named_store_render::decode;
use recant_mir::interp::Cell;
use recant_syntax::render::string;

pub(super) struct RpcReply<'a> {
    pub(super) ok: bool,
    pub(super) id_json: &'a str,
    pub(super) method: Option<&'a str>,
    pub(super) direction: &'static str,
    pub(super) diff_range: (usize, usize),
    pub(super) stopped_reason: &'a str,
    pub(super) error: Option<&'a str>,
    pub(super) extra: Option<String>,
}

fn park_name(cell: &Cell) -> &'static str {
    match cell.park {
        None => "live",
        Some(false) => "peak",
        Some(true) => "NullZero",
    }
}

fn pc_json(s: &Session, view: &View<'_>) -> String {
    let site = s.site();
    let frame = s.frames().last();
    let proc_name = frame.map(|f| f.proc.as_str()).or_else(|| {
        s.cursor
            .checked_sub(1)
            .map(|i| s.report.events[i].proc.as_str())
    });
    let pos = site.and_then(|st| view.locations.at(st));
    let block = site.map_or("null".into(), |st| st.block.to_string());
    let instr = site
        .and_then(|st| st.instr)
        .map_or("null".into(), |n| n.to_string());
    let line = pos.map_or("null".into(), |p| p.line.to_string());
    let col = pos.map_or("null".into(), |p| p.col.to_string());
    format!(
        "{{\"proc\":{},\"block\":{block},\"instr\":{instr},\"line\":{line},\"col\":{col},\"depth\":{}}}",
        proc_name.map_or("null".into(), string),
        s.depth(),
    )
}

fn registers_json(s: &Session) -> String {
    let fields: Vec<String> = s
        .names
        .iter()
        .zip(&s.state.vars)
        .map(|(name, cell)| format!("{}:{}", string(name), cell.w))
        .collect();
    format!("{{{}}}", fields.join(","))
}

fn parks_json(s: &Session) -> String {
    let fields: Vec<String> = s
        .names
        .iter()
        .zip(&s.state.vars)
        .map(|(name, cell)| format!("{}:{}", string(name), string(park_name(cell))))
        .collect();
    format!("{{{}}}", fields.join(","))
}

pub(super) fn diff_json(s: &Session, from: usize, to: usize) -> Result<String, String> {
    let a = s.state_at(from)?;
    let b = s.state_at(to)?;
    let mut regs = Vec::new();
    for (name, (x, y)) in s.names.iter().zip(a.vars.iter().zip(&b.vars)) {
        let px = park_name(x);
        let py = park_name(y);
        if x.w == y.w && px == py {
            continue;
        }
        regs.push(format!(
            "{{\"name\":{},\"before\":{},\"after\":{},\"park_before\":{},\"park_after\":{}}}",
            string(name),
            x.w,
            y.w,
            string(px),
            string(py),
        ));
    }
    let mut mem = Vec::new();
    for (addr, (x, y)) in a.mem.iter().zip(&b.mem).enumerate() {
        if x != y {
            mem.push(format!("{{\"addr\":{addr},\"before\":{x},\"after\":{y}}}"));
        }
    }
    Ok(format!(
        "{{\"from\":{from},\"to\":{to},\"registers\":[{}],\"memory\":[{}]}}",
        regs.join(","),
        mem.join(","),
    ))
}

pub(super) fn breakpoints_json(s: &Session) -> String {
    let items: Vec<String> = s
        .breaks
        .iter()
        .map(|(id, bp)| {
            format!(
                "{{\"id\":{id},\"description\":{},\"enabled\":{}}}",
                string(&bp.describe()),
                bp.enabled,
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

pub(super) fn watches_json(s: &Session) -> String {
    let items: Vec<String> = s
        .watches
        .iter()
        .map(|(name, w)| {
            format!(
                "{{\"target\":{},\"description\":{},\"enabled\":{}}}",
                string(name),
                string(&watch::describe(name, w.cond.as_ref())),
                w.enabled,
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

pub(super) fn audit_json(
    s: &Session,
    view: &View<'_>,
    proc_filter: Option<&str>,
) -> Result<String, String> {
    if let Some(name) = proc_filter
        && !s.procedures.iter().any(|p| p == name)
    {
        return Err(format!("unknown procedure `{name}`"));
    }
    let mut burn_events = Vec::new();
    let mut park_count = 0usize;
    let mut io_count = 0usize;
    let mut horizon_count = 0usize;
    for (i, e) in s.report.events.iter().enumerate() {
        if proc_filter.is_some_and(|p| e.proc != p) {
            continue;
        }
        if events::is_burn(&e.op) {
            let deltas: Vec<_> = e.deltas.iter().collect();
            burn_events.push(events::event_json(view, i, e, &deltas));
        }
        if events::is_park(&e.op) {
            park_count += 1;
        }
        if events::is_io(&e.op) {
            io_count += 1;
        }
        if events::is_horizon(&e.op) {
            horizon_count += 1;
        }
    }
    let burn_count = burn_events.len();
    let zero_burn = burn_count == 0;
    let reversible = zero_burn && io_count == 0 && !s.report.truncated;
    let mut ancillas = Vec::new();
    let mut dirty_ancillas = 0usize;
    let declared = s.declared.min(s.names.len());
    for i in declared..s.names.len() {
        let cell = &s.state.vars[i];
        let init = s.report.initial_state.vars[i].w;
        let clean = cell.w == 0 && !matches!(cell.park, Some(false));
        if !clean {
            dirty_ancillas += 1;
        }
        ancillas.push(format!(
            "{{\"name\":{},\"value\":{},\"initial\":{},\"park\":{},\"clean\":{clean}}}",
            string(&s.names[i]),
            cell.w,
            init,
            string(park_name(cell)),
        ));
    }
    let max_depth = s
        .report
        .frames
        .iter()
        .filter_map(|f| f.last().map(|frame| frame.depth))
        .max()
        .unwrap_or(0);
    Ok(format!(
        "{{\"proc\":{},\"reversible\":{reversible},\"zero_burn\":{zero_burn},\"burns\":{burn_count},\"burn_events\":[{}],\"parks\":{park_count},\"park_flags\":{},\"io\":{io_count},\"horizons\":{horizon_count},\"declared_registers\":{declared},\"total_registers\":{},\"ancillas\":[{}],\"dirty_ancillas\":{dirty_ancillas},\"step\":{},\"total_steps\":{},\"executed_steps\":{},\"truncated\":{},\"max_depth\":{max_depth}}}",
        proc_filter.map_or("null".into(), string),
        burn_events.join(","),
        parks_json(s),
        s.names.len(),
        ancillas.join(","),
        s.cursor,
        s.report.events.len(),
        s.report.steps,
        s.report.truncated,
    ))
}

fn named_field(s: &Session, view: &View<'_>) -> String {
    if !view.named {
        return String::new();
    }
    let json = path::layout(view.host)
        .and_then(|l| decode(l, &s.names, &s.words()))
        .map_or("null".into(), |n| n.json());
    format!(",\"named\":{json}")
}

pub(super) fn response_line(s: &Session, view: &View<'_>, r: &RpcReply<'_>) -> String {
    let diff = diff_json(s, r.diff_range.0, r.diff_range.1).unwrap_or_else(|_| {
        format!(
            "{{\"from\":{},\"to\":{},\"registers\":[],\"memory\":[]}}",
            s.cursor, s.cursor
        )
    });
    let extra = match &r.extra {
        Some(fields) if !fields.is_empty() => format!(",{fields}"),
        _ => String::new(),
    };
    format!(
        "{{\"schema\":\"recant.debug.rpc.v1\",\"ok\":{},\"id\":{},\"method\":{},\"pc\":{},\"step\":{},\"total_steps\":{},\"direction\":{},\"registers\":{},\"memory\":{:?},\"parks\":{},\"diff\":{diff},\"stopped_reason\":{},\"error\":{}{}{}}}\n",
        r.ok,
        r.id_json,
        r.method.map_or("null".into(), string),
        pc_json(s, view),
        s.cursor,
        s.report.events.len(),
        string(r.direction),
        registers_json(s),
        s.state.mem,
        parks_json(s),
        string(r.stopped_reason),
        r.error.map_or("null".into(), string),
        named_field(s, view),
        extra,
    )
}
