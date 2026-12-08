#[doc = "Debugger command-line options."]
pub mod args;
mod cmd;
mod engine;
mod json;
mod render;

use crate::{exit::Exit, stages};
use cmd::Command;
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
    let src = stages::read(&args.file)?;
    let (module, map) = stages::module_mapped(&args.file, &src, args.opt)?;
    let run = crate::named_store::resolve(&args.file, &module, &args.sets, &args.run)?;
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
    let mut session = Session::new(module.vars, procedures, report);
    let view = View {
        file: &args.file,
        source: &src,
        locations: crate::run_trace::Locations {
            map: map.as_ref(),
            lines: Lines::new(&src),
        },
    };
    if args.json {
        stages::say(&format!(
            "{{\"event\":\"start\",{}}}\n",
            json::snapshot(&session, &view)
        ))?;
    } else {
        stages::say(&view.status(&session))?;
    }
    let mut last = None;
    if let Some(commands) = &args.commands {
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
        if cmd::repeats(&command) {
            *last = Some(text.into());
        }
        quit = matches!(command, Command::Quit);
        dispatch(command, s, view)
    });
    let output = if json {
        json::response(text, &result, s, view)
    } else {
        match result {
            Ok(text) => text,
            Err(e) => format!("error: {e}\n"),
        }
    };
    stages::say(&output)?;
    Ok(quit)
}

fn dispatch(command: Command, s: &mut Session, view: &View<'_>) -> Result<String, String> {
    match command {
        Command::Move(nav, count) => s.navigate(nav, count, &view.locations),
        Command::Goto(step) => s.jump(step, &view.locations)?,
        Command::Break(value) => {
            return s
                .add_break(&value, &view.locations, view.source.lines().count())
                .map(|id| format!("breakpoint {id}: {value}\n"));
        }
        Command::Breaks => return Ok(render::breaks(s)),
        Command::Delete(id) => {
            s.breaks
                .remove(&id)
                .ok_or_else(|| format!("unknown breakpoint {id}"))?;
            return Ok(format!("deleted breakpoint {id}\n"));
        }
        Command::Watch(value) => {
            let value = s.watch_target(&value)?;
            s.watches.insert(value.clone());
            return Ok(format!("watch {value}\n"));
        }
        Command::Watches => {
            return Ok(format!(
                "watches:\n{}",
                s.watches
                    .iter()
                    .map(|s| format!("  {s}\n"))
                    .collect::<String>()
            ));
        }
        Command::Unwatch(value) => {
            let value = s.watch_target(&value)?;
            if !s.watches.remove(&value) {
                return Err(format!("unknown watch {value}"));
            }
            return Ok(format!("removed watch {value}\n"));
        }
        Command::Print(target) => return render::variables(s, target.as_deref()),
        Command::Mem(addr, len) => return render::memory(s, addr, len),
        Command::Backtrace => return Ok(view.backtrace(s)),
        Command::List(radius) => return view.list(s, radius),
        Command::Status => {}
        Command::Help => return Ok(render::HELP.into()),
        Command::Quit => return Ok("bye\n".into()),
    }
    Ok(view.status(s))
}
