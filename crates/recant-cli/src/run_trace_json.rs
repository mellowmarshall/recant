use crate::run_trace::{Locations, direction};
use recant_ast::span::Pos;
use recant_mir::{
    interp::{State, TraceReport},
    ir::Dir,
};
use recant_syntax::render::string;

pub(crate) fn store(names: &[String], state: &State) -> String {
    let vars = names
        .iter()
        .zip(&state.vars)
        .map(|(name, cell)| format!("{}:{}", string(name), cell.w))
        .collect::<Vec<_>>()
        .join(",");
    let parks = state
        .vars
        .iter()
        .map(|c| c.park.map_or(0, |z| if z { 2 } else { 1 }))
        .collect::<Vec<_>>();
    format!(
        "\"vars\":{{{vars}}},\"memory\":{:?},\"parks\":{parks:?}",
        state.mem
    )
}

fn pos(pos: Option<Pos>) -> String {
    pos.map_or("null".into(), |p| {
        format!("{{\"line\":{},\"col\":{}}}", p.line, p.col)
    })
}

fn coordinates(pos: Option<Pos>) -> String {
    pos.map_or("\"line\":null,\"col\":null".into(), |p| {
        format!("\"line\":{},\"col\":{}", p.line, p.col)
    })
}

pub(crate) fn outputs(output: &[u32]) -> String {
    if output.is_empty() {
        String::new()
    } else {
        format!(",\"outputs\":{output:?}")
    }
}

pub(crate) fn mir(
    names: &[String],
    dir: Dir,
    report: &TraceReport,
    locations: &Locations<'_>,
    trace: bool,
    output: &[u32],
) -> String {
    let state = match &report.result {
        Ok(s) => s,
        Err(_) => report.store_at_stop.as_ref().expect("stop has a store"),
    };
    let fields = store(names, state);
    let mut text = format!(
        "{{\"ok\":{},\"direction\":{},\"engine\":\"mir\",\"steps\":{},{}",
        report.result.is_ok(),
        string(direction(dir)),
        report.steps,
        fields
    );
    match &report.result {
        Ok(_) => text += &format!(",\"final_store\":{{{fields}}}"),
        Err(stop) => {
            let frames = report
                .backtrace
                .iter()
                .map(|f| {
                    format!(
                        "{{\"proc\":{},\"dir\":{},\"depth\":{},{}}}",
                        string(&f.proc),
                        string(direction(f.dir)),
                        f.depth,
                        coordinates(locations.at(f.site))
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            text += &format!(
                ",\"stop\":{},\"stop_location\":{},\"backtrace\":[{frames}],\"store_at_stop\":{{{fields}}}",
                string(stop.name()),
                pos(report.stop_site.and_then(|s| locations.at(s)))
            );
        }
    }
    if trace {
        let events = report.events.iter().map(|e| {
            let deltas = e.deltas.iter().map(|d| format!("{{\"target\":{},\"before\":{},\"after\":{}}}", string(&d.target), d.before, d.after)).collect::<Vec<_>>().join(",");
            let proc_index = e.site.proc_index.map_or("null".into(), |n| n.to_string());
            let instr = e.site.instr.map_or("null".into(), |n| n.to_string());
            format!("{{\"step\":{},\"proc\":{},\"dir\":{},\"depth\":{},\"site\":{{\"proc_index\":{proc_index},\"block\":{},\"instr\":{instr}}},{},\"op\":{},\"deltas\":[{deltas}]}}", e.step, string(&e.proc), string(direction(e.dir)), e.depth, e.site.block, coordinates(locations.at(e.site)), string(&e.op))
        }).collect::<Vec<_>>().join(",");
        text += &format!(",\"truncated\":{},\"events\":[{events}]", report.truncated);
    }
    text + &outputs(output) + "}\n"
}
