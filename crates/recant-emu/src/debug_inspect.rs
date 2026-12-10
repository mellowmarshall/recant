use std::error::Error;
use std::io::{self, Write};

use crate::debug::Session;
use crate::debug_cmd::{address, decimal};
use crate::debug_fmt;

#[doc = "Whether `command` is `labels`, `status`, `regs` or `mem`, with or without a `/FORMAT` suffix."]
pub(crate) fn handles(command: &str) -> bool {
    let name = command.split('/').next().unwrap_or_default();
    matches!(name, "labels" | "status" | "regs" | "mem")
}

#[doc = "Run `labels`, `status`, `regs[/x|u|d|b]` or `mem[/x|u|d|b] [START [LEN]]`. None of them executes steps, changes the previous state or shows displays."]
pub(crate) fn command(
    session: &Session,
    out: &mut impl Write,
    command: &str,
    args: &[&str],
) -> Result<(), Box<dyn Error>> {
    let (name, spec) = match command.split_once('/') {
        Some((name, spec)) => (name, Some(spec)),
        None => (command, None),
    };
    let formatted = matches!(name, "regs" | "mem");
    if let Some(spec) = spec.filter(|spec| formatted && !matches!(*spec, "x" | "u" | "d" | "b")) {
        return Err(format!("invalid {name} format '/{spec}': expected /x, /u, /d or /b").into());
    }
    let spec = spec.unwrap_or("d");
    match (command, name, args) {
        ("labels", _, []) => labels(out, session)?,
        ("status", _, []) => status(out, session)?,
        (_, "regs", []) => debug_fmt::regs(out, session, spec)?,
        (_, "mem", _) if args.len() <= 2 => mem(out, session, spec, args)?,
        _ => {
            return Err(format!("invalid command or arguments for '{command}' (see help)").into());
        }
    }
    Ok(())
}

fn labels(out: &mut impl Write, session: &Session) -> io::Result<()> {
    let mut labels: Vec<_> = session
        .labels()
        .iter()
        .map(|(name, &pc)| (pc, name))
        .collect();
    labels.sort();
    if labels.is_empty() {
        writeln!(out, "no labels")?;
    }
    for (pc, name) in labels {
        let instruction = debug_fmt::instruction_at(session, pc);
        writeln!(out, "{name}: pc={pc} | {instruction}")?;
    }
    Ok(())
}

fn count(total: usize, disabled: usize) -> String {
    if disabled == 0 {
        total.to_string()
    } else {
        format!("{total} ({disabled} disabled)")
    }
}

fn status(out: &mut impl Write, session: &Session) -> io::Result<()> {
    let previous = match (session.previous_step(), session.previous()) {
        (Some(step), Some(machine)) => {
            format!("step {step} | {}", debug_fmt::location(session, machine.pc))
        }
        _ => "none".into(),
    };
    let breaks = session.breaks();
    let breaks_off = breaks.iter().filter(|&&pc| !session.break_enabled(pc));
    let watches = session.watches().len();
    let watches_off = (0..watches).filter(|&index| !session.watch_enabled(index));
    let displays_off = session.displays.values().filter(|d| !d.is_enabled());
    let totals = session.totals();
    writeln!(out, "position: {}", debug_fmt::position_text(session))?;
    writeln!(
        out,
        "step limit: {} (initial {})",
        session.max_steps, session.initial_max_steps
    )?;
    writeln!(out, "previous: {previous}")?;
    let breaks = count(breaks.len(), breaks_off.count());
    writeln!(out, "breakpoints: {breaks}")?;
    writeln!(out, "watchpoints: {}", count(watches, watches_off.count()))?;
    let displays = count(session.displays.len(), displays_off.count());
    writeln!(out, "displays: {displays}")?;
    writeln!(out, "marks: {}", session.marks.len())?;
    writeln!(
        out,
        "executed: {} ({} forward, {} backward)",
        totals.executed(),
        totals.forward,
        totals.backward
    )
}

fn mem(
    out: &mut impl Write,
    session: &Session,
    spec: &str,
    args: &[&str],
) -> Result<(), Box<dyn Error>> {
    let words = &session.machine().mem;
    let start = args.first().map(|n| address(n)).transpose()?.unwrap_or(0) as usize;
    let remaining = words
        .len()
        .checked_sub(start)
        .ok_or("memory start is out of bounds")?;
    let len = args
        .get(1)
        .map(|n| decimal::<usize>(n, "memory length"))
        .transpose()?
        .unwrap_or(remaining.min(16));
    if len > remaining {
        return Err("memory range is out of bounds".into());
    }
    debug_fmt::mem(out, start, &words[start..start + len], spec)?;
    Ok(())
}
