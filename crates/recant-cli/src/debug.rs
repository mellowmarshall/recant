#[doc = "Debugger command-line options."]
pub mod args;
mod audit;
mod cmd;
mod cmd_types;
mod cond;
mod cond_enum;
mod cond_lex;
mod display;
mod engine;
mod events;
mod json;
mod path;
mod render;
mod rpc;
mod rpc_json;
mod rpc_verbs;
mod watch;

use crate::{exit::Exit, stages};
use audit::Reply;
use cmd_types::{Command, ToggleTarget};
use engine::Session;
use recant_ast::span::Lines;
use recant_mir::{
    interp::{State, Streams, run_traced_io},
    ir::Dir,
};
use render::View;
use std::io::{BufRead, IsTerminal, Write};

pub(crate) fn help() -> &'static str {
    render::HELP
}

pub(crate) fn command(args: &args::Args) -> Result<Exit, Exit> {
    let name = args.path();
    let preloaded_script = if args.stdin {
        args.script.as_deref().map(stages::read).transpose()?
    } else {
        None
    };
    let (src, manifest) = if args.stdin {
        let m = crate::project::configuration(name)?;
        (crate::check_gate::read_stdin()?, Some(m))
    } else {
        (stages::read(&args.file)?, None)
    };
    let unnamed_stdin = args.stdin && args.stdin_filepath.is_none();
    let parse_path = if unnamed_stdin {
        std::path::Path::new("")
    } else {
        std::path::Path::new(name)
    };
    let compiled =
        stages::compile_native_with_manifest(name, parse_path, &src, args.opt, true, manifest)?;
    let module = compiled.module;
    let map = (!args.opt).then_some(compiled.map);
    if args.zero_burn {
        crate::zero_burn_gate::refuse(name, &module)?;
    }
    let run = crate::named_store::resolve_prepared(
        name,
        &src,
        &module,
        &args.sets,
        &args.run,
        &compiled.arrays,
        compiled.layout.as_ref(),
        &|p| compiled.imports.read(p),
    )?;
    let words = stages::start(&module, &run)?;
    let start = State::flat(module.vars.len(), &words).ok_or(Exit::Internal)?;
    let dir = if args.run.backward {
        Dir::Backward
    } else {
        Dir::Forward
    };
    let mut streams = Streams {
        input: args.input.iter().copied().collect(),
        output: Vec::new(),
    };
    let report = stages::checked(&module, |c| {
        Ok(run_traced_io(
            c,
            dir,
            (args.run.fuel, args.run.budget),
            start,
            &mut streams,
            args.max_events,
        ))
    })?;
    let procedures = std::iter::once(&module.main)
        .chain(&module.procs)
        .map(|p| p.name.clone())
        .collect();
    let host = match compiled.layout {
        Some(Ok(layout)) => Ok(layout),
        Some(Err(ds)) if args.named => {
            stages::report(name, &ds, &src);
            return Err(Exit::Diagnostics);
        }
        Some(Err(_)) | None => Err("the host layout of this program could not be read".into()),
    };
    let declared = compiled.contracted.declared;
    let mut session = Session::new(module.vars, declared, procedures, report);
    let view = View {
        host: &host,
        named: args.named,
        file: name,
        source: &src,
        locations: crate::run_trace::Locations {
            map: map.as_ref(),
            lines: Lines::new(&src),
        },
    };
    let script = match preloaded_script {
        Some(text) => Some(text),
        None => match args.script.as_deref() {
            Some("-") => Some(
                std::io::read_to_string(std::io::stdin().lock())
                    .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))?,
            ),
            Some(path) => Some(stages::read(path)?),
            None => None,
        },
    };
    if args.rpc {
        return rpc::run(&mut session, &view, script.as_deref(), args.run.backward);
    }
    if args.json {
        stages::say(&format!(
            "{{\"event\":\"start\",{}}}\n",
            json::snapshot(&session, &view)
        ))?;
    } else {
        stages::say(&view.status(&session))?;
    }
    let mut last = None;
    if let Some(text) = &script {
        for line in text.lines() {
            let cmd = line.trim();
            if cmd.is_empty() {
                continue;
            }
            if execute(cmd, &mut last, &mut session, &view, args.json)? {
                break;
            }
        }
    } else if let Some(commands) = &args.commands {
        for text in commands
            .split([';', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if execute(text, &mut last, &mut session, &view, args.json)? {
                break;
            }
        }
    } else {
        let stdin = std::io::stdin();
        let terminal = stdin.is_terminal() && !args.json;
        let mut input = stdin.lock();
        loop {
            if terminal {
                stages::say("debug> ")?;
                std::io::stdout().flush().map_err(|_| Exit::Io)?;
            }
            let mut line = String::new();
            if input
                .read_line(&mut line)
                .map_err(|e| stages::fail(Exit::Io, e))?
                == 0
            {
                break;
            }
            let text = if line.trim().is_empty() {
                last.as_deref().unwrap_or("status")
            } else {
                line.trim()
            }
            .to_owned();
            if execute(&text, &mut last, &mut session, &view, args.json)? {
                break;
            }
        }
    }
    Ok(Exit::Ok)
}

fn execute(
    text: &str,
    last: &mut Option<String>,
    s: &mut Session,
    view: &View<'_>,
    json: bool,
) -> Result<bool, Exit> {
    if text.starts_with('#') {
        return Ok(false);
    }
    let mut quit = false;
    let result = cmd::parse(text).and_then(|command| {
        let repeat = cmd::repeats(&command);
        quit = matches!(command, Command::Quit);
        let reply = dispatch(command, s, view)?;
        if repeat {
            *last = Some(text.into());
        }
        Ok(reply)
    });
    let output = if json {
        json::response(text, &result, s, view)
    } else {
        match result {
            Ok(reply) => reply.text,
            Err(e) => format!("error: {e}\n"),
        }
    };
    stages::say(&output)?;
    Ok(quit)
}

fn toggled(on: bool) -> &'static str {
    match on {
        true => "enabled",
        false => "disabled",
    }
}

fn toggle_all(s: &mut Session, target: ToggleTarget, on: bool) -> Reply {
    let all = matches!(target, ToggleTarget::All);
    let (mut breaks, mut watches, mut displays) = (0, 0, 0);
    if all || matches!(target, ToggleTarget::Breaks) {
        s.breaks.values_mut().for_each(|b| b.enabled = on);
        breaks = s.breaks.len();
    }
    if all || matches!(target, ToggleTarget::Watches) {
        s.watches.values_mut().for_each(|w| w.enabled = on);
        watches = s.watches.len();
    }
    if all || matches!(target, ToggleTarget::Displays) {
        s.displays.values_mut().for_each(|d| d.enabled = on);
        displays = s.displays.len();
    }
    let command = if on { "enable" } else { "disable" };
    let (name, text) = match target {
        ToggleTarget::Breaks => ("breaks", audit::cleared(breaks, "breakpoint")),
        ToggleTarget::Watches => ("watches", audit::cleared(watches, "watchpoint")),
        ToggleTarget::Displays => ("displays", audit::cleared(displays, "display")),
        ToggleTarget::All => (
            "all",
            format!(
                "{}, {}, {}",
                audit::cleared(breaks, "breakpoint"),
                audit::cleared(watches, "watchpoint"),
                audit::cleared(displays, "display")
            ),
        ),
    };
    let fields = format!(
        "\"target\":\"{name}\",\"breaks\":{breaks},\"watches\":{watches},\"displays\":{displays}"
    );
    audit::reply(format!("{} {text}\n", toggled(on)), command, fields)
}

fn dispatch(command: Command, s: &mut Session, view: &View<'_>) -> Result<Reply, String> {
    match command {
        Command::Burns => return Ok(events::burns(s, view)),
        Command::Parks => return Ok(events::parks(s, view)),
        Command::Ios => return Ok(events::ios(s, view)),
        Command::Mems => return Ok(events::mems(s, view)),
        Command::Swaps => return Ok(events::swaps(s, view)),
        Command::Flags(target) => return audit::flags(s, view, target.as_deref()),
        Command::History(target) => return audit::history(s, view, target.as_deref()),
        Command::Diff(from, to) => {
            let from = s.resolve_step(&from)?;
            let to = to.map(|t| s.resolve_step(&t)).transpose()?;
            return audit::diff(s, from, to);
        }
        Command::Mark(name) => {
            s.marks.insert(name.clone(), s.cursor);
            return Ok(format!("marked {name} at step {}\n", s.cursor).into());
        }
        Command::Marks => return Ok(audit::marks(s)),
        Command::Unmark(name) => {
            s.marks
                .remove(&name)
                .ok_or_else(|| format!("no mark `{name}`"))?;
            return Ok(format!("unmarked {name}\n").into());
        }
        Command::Stats => return Ok(audit::stats(s)),
        Command::Clear(target) => return Ok(audit::clear(s, target)),
        Command::ToggleAll(target, on) => return Ok(toggle_all(s, target, on)),
        Command::Calls(proc) => return events::calls(s, view, proc.as_deref()),
        Command::Branches(proc) => return events::branches(s, view, proc.as_deref()),
        Command::Updates(proc) => return events::updates(s, view, proc.as_deref()),
        Command::Horizons(proc) => return events::horizons(s, view, proc.as_deref()),
        Command::Ins(proc) => return events::ins(s, view, proc.as_deref()),
        Command::Outs(proc) => return events::outs(s, view, proc.as_deref()),
        Command::Returns(proc) => return events::returns(s, view, proc.as_deref()),
        Command::Move(nav, count) => s.navigate(nav, count, &view.locations),
        Command::Goto(target) => {
            let step = s.resolve_step(&target)?;
            s.jump(step, &view.locations)?;
        }
        Command::Until(forward, text) => {
            let cond = cond::parse(&text, s, view.host)?;
            s.run_until(forward, &cond, &view.locations);
        }
        Command::Break(value, cond) => {
            let cond = cond.map(|c| cond::parse(&c, s, view.host)).transpose()?;
            let shown = cond
                .as_ref()
                .map_or(value.clone(), |c| format!("{value} if {}", c.text));
            return s
                .add_break(&value, cond, &view.locations, view.source.lines().count())
                .map(|id| format!("breakpoint {id}: {shown}\n").into());
        }
        Command::Breaks => return Ok(render::breaks(s).into()),
        Command::Delete(id) => {
            s.breaks
                .remove(&id)
                .ok_or_else(|| format!("unknown breakpoint {id}"))?;
            return Ok(format!("deleted breakpoint {id}\n").into());
        }
        Command::Watch(value, cond) => {
            let (value, targets) = watch::target(s, view.host, &value)?;
            let cond = cond.map(|c| cond::parse(&c, s, view.host)).transpose()?;
            let shown = watch::describe(&value, cond.as_ref());
            s.watches.insert(
                value,
                watch::Watch {
                    targets,
                    cond,
                    enabled: true,
                },
            );
            return Ok(format!("watch {shown}\n").into());
        }
        Command::Watches => return Ok(render::watches(s).into()),
        Command::Unwatch(value) => {
            let (value, _) = watch::target(s, view.host, &value)?;
            if s.watches.remove(&value).is_none() {
                return Err(format!("unknown watch {value}"));
            }
            return Ok(format!("removed watch {value}\n").into());
        }
        Command::Eval(text) => {
            let cond = cond::parse(&text, s, view.host)?;
            return Ok(format!("{} = {}\n", cond.text, cond.holds(&s.state)).into());
        }
        Command::ToggleBreak(id, on) => {
            s.breaks
                .get_mut(&id)
                .ok_or_else(|| format!("unknown breakpoint {id}"))?
                .enabled = on;
            return Ok(format!("{} breakpoint {id}\n", toggled(on)).into());
        }
        Command::ToggleWatch(value, on) => {
            let (value, _) = watch::target(s, view.host, &value)?;
            s.watches
                .get_mut(&value)
                .ok_or_else(|| format!("unknown watch {value}"))?
                .enabled = on;
            return Ok(format!("{} watch {value}\n", toggled(on)).into());
        }
        Command::PrintAs(format, target) => {
            return path::show_as(s, view.host, format, &target).map(Into::into);
        }
        Command::Print(target) => {
            return match target {
                Some(t) => display::print(s, view.host, &t),
                None => render::variables(s, None),
            }
            .map(Into::into);
        }
        Command::Display(format, target) => {
            return display::add(s, view.host, format, target).map(Into::into);
        }
        Command::Displays => return Ok(display::list(s).into()),
        Command::Undisplay(id) => {
            s.displays
                .remove(&id)
                .ok_or_else(|| format!("unknown display {id}"))?;
            return Ok(format!("removed display {id}\n").into());
        }
        Command::ToggleDisplay(id, on) => {
            s.displays
                .get_mut(&id)
                .ok_or_else(|| format!("unknown display {id}"))?
                .enabled = on;
            return Ok(format!("{} display {id}\n", toggled(on)).into());
        }
        Command::State(target) => {
            return path::show(s, view.host, target.as_deref()).map(Into::into);
        }
        Command::Mem(format, addr, len) => {
            return render::memory_as(s, format, addr, len).map(Into::into);
        }
        Command::Procs => return Ok(audit::procs(s)),
        Command::Backtrace => return Ok(view.backtrace(s).into()),
        Command::List(radius) => return view.list(s, radius).map(Into::into),
        Command::Status => {}
        Command::Help => return Ok(String::from(render::HELP).into()),
        Command::Quit => return Ok(String::from("bye\n").into()),
    }
    Ok(view.status(s).into())
}
