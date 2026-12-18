use crate::{
    args::{Engine, RunOpts},
    exit::Exit,
    stages,
};
use recant_ast::span::{Lines, Pos};
use recant_mir::{
    interp::{State, Streams, TraceReport, TraceSite, run_traced_io},
    ir::{Dir, Module},
    lower::SourceMap,
};

pub(crate) fn parse_limit(
    trace: bool,
    limit: Option<&str>,
    engine: Option<&str>,
) -> Result<Option<usize>, String> {
    if !trace && limit.is_some() {
        return Err("--trace-limit requires --trace".into());
    }
    if trace && matches!(engine, Some("emu" | "native")) {
        return Err("--trace requires --engine mir".into());
    }
    let n = limit.map_or(Ok(1000), |s| {
        s.parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| "--trace-limit must be a positive integer".to_string())
    })?;
    Ok(trace.then_some(n))
}

pub(crate) struct Locations<'a> {
    pub map: Option<&'a SourceMap>,
    pub lines: Lines<'a>,
}

impl Locations<'_> {
    pub fn at(&self, site: TraceSite) -> Option<Pos> {
        self.map?
            .at(site.proc_index, site.site)
            .map(|src| self.lines.pos(src.span.start))
    }
    fn text(&self, site: TraceSite) -> String {
        self.at(site).map_or("?:?".into(), |p| p.to_string())
    }
}

pub(crate) fn direction(dir: Dir) -> &'static str {
    match dir {
        Dir::Forward => "forward",
        Dir::Backward => "backward",
    }
}

pub(crate) struct Flags {
    pub trace: Option<usize>,
    pub json: bool,
    pub pebbled: bool,
    pub parked: bool,
    pub scheduled: bool,
}

pub(crate) fn command(
    src: &str,
    (m, map): (&Module, Option<&SourceMap>),
    opts: &RunOpts,
    input: &[u32],
    layout: Option<&recant_syntax::host_layout::Layout>,
    Flags {
        trace,
        json,
        pebbled,
        parked,
        scheduled,
    }: Flags,
) -> Result<Exit, Exit> {
    let store = stages::start(m, opts)?;
    let start = State::flat(m.vars.len(), &store).ok_or(Exit::Internal)?;
    let dir = if opts.backward {
        Dir::Backward
    } else {
        Dir::Forward
    };
    let locations = Locations {
        map,
        lines: Lines::new(src),
    };
    let (text, exit, last) = stages::checked(m, |c| {
        if opts.engine == Engine::Emu {
            return crate::run_trace_emu::run(c, opts, input, start);
        }
        let mut streams = Streams {
            input: input.iter().copied().collect(),
            output: Vec::new(),
        };
        let report = run_traced_io(
            c,
            dir,
            (opts.fuel, opts.budget),
            start,
            &mut streams,
            trace.unwrap_or(0),
        );
        let exit = if report.result.is_ok() {
            Exit::Ok
        } else {
            Exit::Stop
        };
        let text = if json {
            crate::run_trace_json::mir(
                &m.vars,
                dir,
                &report,
                &locations,
                trace.is_some(),
                &streams.output,
            )
        } else {
            human(&report, &locations, &streams.output)
        };
        Ok((text, exit, report.result.as_ref().ok().map(State::words)))
    })?;
    let text = match text.strip_suffix("}\n").filter(|_| json && pebbled) {
        Some(body) => format!("{body},\"opt_pebble\":true}}\n"),
        None => text,
    };
    let text = match text.strip_suffix("}\n").filter(|_| json && parked) {
        Some(body) => format!("{body},\"opt_park\":true}}\n"),
        None => text,
    };
    let text = match text.strip_suffix("}\n").filter(|_| json && scheduled) {
        Some(body) => format!("{body},\"opt_sched\":true}}\n"),
        None => text,
    };
    let text = match layout {
        None => text,
        Some(layout) => {
            let named = crate::named_store_render::report(layout, &m.vars, last.as_deref(), json)?;
            match text.strip_suffix("}\n").filter(|_| json) {
                Some(body) => format!("{body}{named}}}\n"),
                None => text + &named,
            }
        }
    };
    stages::say(&text)?;
    Ok(exit)
}

fn human(report: &TraceReport, locations: &Locations<'_>, outputs: &[u32]) -> String {
    let mut text = String::new();
    for event in &report.events {
        text += &format!(
            "{} {} {} depth={} {} {}",
            event.step,
            event.proc,
            direction(event.dir),
            event.depth,
            locations.text(event.site),
            event.op
        );
        for delta in &event.deltas {
            text += &format!(" {}: {} -> {}", delta.target, delta.before, delta.after);
        }
        text += "\n";
    }
    text += &format!(
        "steps {}{}\n",
        report.steps,
        if report.truncated {
            " (trace truncated)"
        } else {
            ""
        }
    );
    match &report.result {
        Ok(state) => text += &format!("{}\n", stages::result(Ok(state.words())).0),
        Err(stop) => {
            let site = report.stop_site.map_or("?:?".into(), |s| locations.text(s));
            text += &format!("stop {stop} at {site}\nbacktrace:\n");
            for frame in &report.backtrace {
                text += &format!(
                    "  {} {} depth={} {}\n",
                    frame.proc,
                    direction(frame.dir),
                    frame.depth,
                    locations.text(frame.site)
                );
            }
            if let Some(state) = &report.store_at_stop {
                text += &format!(
                    "store_at_stop {:?} parks {:?}\n",
                    state.words(),
                    state.parks()
                );
            }
        }
    }
    if !outputs.is_empty() {
        text += &format!("outputs {outputs:?}\n");
    }
    text
}
