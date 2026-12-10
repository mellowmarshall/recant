use super::{audit::Reply, display, engine::Session, path, render::View};
use crate::named_store_render::decode;
use crate::{run_trace::direction, run_trace_json::store};
use recant_syntax::render::string;

pub(super) fn snapshot(s: &Session, view: &View<'_>) -> String {
    let frames = s
        .frames()
        .iter()
        .map(|f| {
            let pos = view.locations.at(f.site);
            format!(
                "{{\"proc\":{},\"dir\":{},\"depth\":{},\"file\":{},\"line\":{},\"col\":{}}}",
                string(&f.proc),
                string(direction(f.dir)),
                f.depth,
                string(view.file),
                pos.map_or("null".into(), |p| p.line.to_string()),
                pos.map_or("null".into(), |p| p.col.to_string())
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let stop = if s.stopped() {
        s.report
            .result
            .as_ref()
            .err()
            .map_or("null".into(), |e| string(e.name()))
    } else {
        "null".into()
    };
    let hit = s.hit.as_ref().map_or("null".into(), |h| string(h));
    let pos = s.site().and_then(|site| view.locations.at(site));
    let last = s.cursor.checked_sub(1).map_or("null".into(), |i| {
        let e = &s.report.events[i];
        let deltas = e
            .deltas
            .iter()
            .map(|d| {
                format!(
                    "{{\"target\":{},\"before\":{},\"after\":{}}}",
                    string(&d.target),
                    d.before,
                    d.after
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"op\":{},\"proc\":{},\"dir\":{},\"deltas\":[{deltas}]}}",
            string(&e.op),
            string(&e.proc),
            string(direction(e.dir))
        )
    });
    format!(
        "\"step\":{},\"total_steps\":{},\"executed_steps\":{},\"phase\":{},\"truncated\":{},\"stop\":{stop},\"hit\":{hit},\"backtrace\":[{frames}],\"last\":{last},\"line\":{},\"col\":{},{}",
        s.cursor,
        s.report.events.len(),
        s.report.steps,
        string(s.phase()),
        s.report.truncated,
        pos.map_or("null".into(), |p| p.line.to_string()),
        pos.map_or("null".into(), |p| p.col.to_string()),
        store(&s.names, &s.state)
    ) + &named(s, view)
        + &display::json(s, view.host)
}

fn named(s: &Session, view: &View<'_>) -> String {
    if !view.named {
        return String::new();
    }
    let json = path::layout(view.host)
        .and_then(|l| decode(l, &s.names, &s.words()))
        .map_or("null".into(), |n| n.json());
    format!(",\"named\":{json}")
}

pub(super) fn response(
    command: &str,
    result: &Result<Reply, String>,
    s: &Session,
    view: &View<'_>,
) -> String {
    let (field, text, audit) = match result {
        Ok(reply) => ("output", &reply.text, reply.audit.as_ref()),
        Err(text) => ("error", text, None),
    };
    let audit = audit.map_or(String::new(), |a| format!("\"audit\":{a},"));
    format!(
        "{{\"command\":{},\"ok\":{},\"{field}\":{},{audit}{}}}\n",
        string(command),
        result.is_ok(),
        string(text),
        snapshot(s, view)
    )
}
