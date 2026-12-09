use super::check::Built;
use super::exec::{self, Limits, Store, hidden};
use super::render::{self, label};
use super::session::Defs;
use super::{Reply, inspect};
use crate::run_trace::direction;
use recant_mir::interp::{State, Streams, TraceDelta, TraceEvent, run_traced_io};
use recant_mir::ir::Dir;
use recant_syntax::render::string;

const TRACE_LIMIT: usize = 1000;

fn short(dir: Dir) -> &'static str {
    match dir {
        Dir::Forward => "fwd",
        Dir::Backward => "bwd",
    }
}

fn target(built: &Built, d: &TraceDelta) -> Option<String> {
    if let Some(name) = d
        .target
        .strip_prefix("park(")
        .and_then(|t| t.strip_suffix(')'))
    {
        return (!hidden(name)).then(|| format!("park({})", label(name)));
    }
    if let Some(addr) = d
        .target
        .strip_prefix("m[")
        .and_then(|t| t.strip_suffix(']'))
    {
        let Ok(addr) = addr.parse::<u32>() else {
            return Some(d.target.clone());
        };
        return match built
            .arrays
            .iter()
            .find(|r| (r.base..r.base + r.len).contains(&addr))
        {
            Some(r) if hidden(&r.name) => None,
            Some(r) => Some(format!("{}[{}]", r.name, addr - r.base)),
            None => Some(d.target.clone()),
        };
    }
    (!hidden(&d.target)).then(|| label(&d.target))
}

fn event(built: &Built, e: &TraceEvent) -> String {
    let mut line = format!(
        "{} {} {} depth={} {}",
        e.step,
        e.proc,
        short(e.dir),
        e.depth,
        e.op
    );
    for d in &e.deltas {
        if let Some(t) = target(built, d) {
            line += &format!(" {t}: {} -> {}", d.before, d.after);
        }
    }
    line + "\n"
}

pub(super) fn run(
    defs: &Defs,
    store: &Store,
    stmt: Option<&str>,
    dir: Dir,
    limits: Limits,
) -> Result<Reply, String> {
    let p = exec::prepare(defs, stmt, limits.opt)?;
    let checked = p.checked()?;
    let start = State::flat(p.module.vars.len(), &p.flat(store)).ok_or("the store does not fit")?;
    let mut streams = Streams {
        input: Default::default(),
        output: Vec::new(),
    };
    let budget = (limits.fuel, limits.budget);
    let report = run_traced_io(&checked, dir, budget, start, &mut streams, TRACE_LIMIT);
    let mut text = format!("trace (mir, {})\n", direction(dir));
    for e in &report.events {
        text += &event(&p.built, e);
    }
    let shown = report.events.len();
    text += &format!("steps {}", report.steps);
    if report.truncated {
        text += &format!(" (trace truncated, showing the first {shown})");
    }
    text += "\n";
    let stop = report.result.as_ref().err().map(|s| s.name());
    match &report.result {
        Ok(end) => text += &render::diff(store, &p.unflat(store, &end.words())),
        Err(why) => {
            text += &format!("stop {}\nbacktrace:\n", why.name());
            for f in &report.backtrace {
                text += &format!("  {} {} depth={}\n", f.proc, short(f.dir), f.depth);
            }
            if let Some(at) = &report.store_at_stop {
                text += "store at stop:\n";
                text += &render::diff(store, &p.unflat(store, &at.words()));
            }
        }
    }
    text += &render::output(&streams.output);
    let output: Vec<String> = streams.output.iter().map(u32::to_string).collect();
    let fields = format!(
        ",\"engine\":\"mir\",\"direction\":{},\"steps\":{},\"truncated\":{},\"trace_ok\":{},\"stop\":{},\"events_shown\":{shown},\"output\":[{}]",
        string(direction(dir)),
        report.steps,
        report.truncated,
        stop.is_none(),
        stop.map_or("null".into(), string),
        output.join(",")
    );
    inspect::with(text, None, fields)
}
