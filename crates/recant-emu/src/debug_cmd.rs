use std::error::Error;
use std::io::{self, BufRead, Write};

use crate::asm_operand::{Labels, eval, reg};
use crate::debug::{Session, Watch};
use crate::debug_cond::{Cond, Operand};
use crate::{debug_display, debug_fmt, debug_inspect, debug_marks, trace};

pub use crate::debug_help::HELP;

#[doc = "Run debugger commands from one string, split on `;` and newlines. `#` starts a comment within a command. Errors name `--commands` and the 1-based command index."]
pub fn run_command_string(
    session: &mut Session,
    text: &str,
    mut output: impl Write,
) -> Result<(), String> {
    let commands = text
        .split([';', '\n'])
        .map(|piece| piece.split('#').next().unwrap_or_default().trim())
        .filter(|command| !command.is_empty());
    for (index, command) in commands.enumerate() {
        let tokens: Vec<_> = command.split_whitespace().collect();
        match execute(session, &mut output, &tokens) {
            Ok(true) => break,
            Ok(false) => {}
            Err(error) => return Err(format!("--commands:{}: {error}", index + 1)),
        }
    }
    Ok(())
}

#[doc = "Read debugger commands from a terminal, pipe or script. Terminal command errors are printed and the prompt resumes. Batch command errors include the source and line number."]
pub fn run_commands(
    session: &mut Session,
    input: impl BufRead,
    mut output: impl Write,
    source: &str,
    interactive: bool,
) -> Result<(), String> {
    let io_error = |error| format!("{source}: {error}");
    let mut lines = input.lines().enumerate();
    let mut last: Option<Vec<String>> = None;
    loop {
        if interactive {
            write!(output, "recant-emu> ").map_err(io_error)?;
            output.flush().map_err(io_error)?;
        }
        let Some((line, text)) = lines.next() else {
            return Ok(());
        };
        let text = text.map_err(io_error)?;
        let command = text.split([';', '#']).next().unwrap_or_default();
        let mut tokens: Vec<&str> = command.split_whitespace().collect();
        if interactive && text.trim().is_empty() {
            tokens = last.iter().flatten().map(String::as_str).collect();
        }
        match execute(session, &mut output, &tokens) {
            Ok(true) => return Ok(()),
            Ok(false) => {
                if interactive && tokens.first().is_some_and(|t| REPEATABLE.contains(t)) {
                    last = Some(tokens.iter().map(|t| t.to_string()).collect());
                }
            }
            Err(error) if interactive && !error.is::<io::Error>() => {
                writeln!(output, "error: {error}").map_err(io_error)?;
            }
            Err(error) => return Err(format!("{source}:{}: {error}", line + 1)),
        }
    }
}

const REPEATABLE: [&str; 30] = [
    "s",
    "step",
    "sb",
    "step-back",
    "c",
    "cont",
    "rc",
    "rcont",
    "burn",
    "rburn",
    "park",
    "rpark",
    "branch",
    "rbranch",
    "memory",
    "rmemory",
    "swap",
    "rswap",
    "shift",
    "rshift",
    "alu",
    "ralu",
    "horizon",
    "rhorizon",
    "in",
    "rin",
    "out",
    "rout",
    "until",
    "runtil",
];

fn execute(
    session: &mut Session,
    out: &mut impl Write,
    tokens: &[&str],
) -> Result<bool, Box<dyn Error>> {
    let quit = dispatch(session, out, tokens)?;
    let stopped = |name| REPEATABLE.contains(name) || matches!(*name, "goto" | "reset");
    if tokens.first().is_some_and(stopped) {
        debug_display::stops(out, session)?;
    }
    Ok(quit)
}

fn dispatch(
    session: &mut Session,
    out: &mut impl Write,
    tokens: &[&str],
) -> Result<bool, Box<dyn Error>> {
    match tokens {
        [] => {}
        ["q" | "quit"] => return Ok(true),
        ["s" | "step" | "sb" | "step-back", count @ ..] if count.len() <= 1 => {
            let count = count
                .first()
                .map(|n| decimal::<u64>(n, "step count"))
                .transpose()?
                .unwrap_or(1);
            session.record_previous();
            let each = |diff| debug_fmt::step(out, diff);
            let report = if matches!(tokens[0], "s" | "step") {
                session.step(count, each)?
            } else {
                session.step_back(count, each)?
            };
            debug_fmt::stop(out, session, report)?;
        }
        ["c" | "cont"] => {
            session.record_previous();
            let report = session.cont();
            debug_fmt::stop(out, session, report)?;
        }
        ["rc" | "rcont"] => {
            session.record_previous();
            let report = session.rcont();
            debug_fmt::stop(out, session, report)?;
        }
        [
            "burn" | "rburn" | "park" | "rpark" | "branch" | "rbranch" | "memory" | "rmemory"
            | "swap" | "rswap" | "shift" | "rshift" | "alu" | "ralu" | "horizon" | "rhorizon"
            | "in" | "rin" | "out" | "rout",
        ] => {
            session.record_previous();
            let report = match tokens[0] {
                "burn" => session.run_to_burn(),
                "rburn" => session.run_to_rburn(),
                "park" => session.run_to_park(),
                "rpark" => session.run_to_rpark(),
                "branch" => session.run_to_branch(),
                "rbranch" => session.run_to_rbranch(),
                "memory" => session.run_to_memory(),
                "rmemory" => session.run_to_rmemory(),
                "swap" => session.run_to_swap(),
                "rswap" => session.run_to_rswap(),
                "shift" => session.run_to_shift(),
                "rshift" => session.run_to_rshift(),
                "alu" => session.run_to_alu(),
                "ralu" => session.run_to_ralu(),
                "horizon" => session.run_to_horizon(),
                "rhorizon" => session.run_to_rhorizon(),
                "in" => session.run_to_in(),
                "rin" => session.run_to_rin(),
                "out" => session.run_to_out(),
                _ => session.run_to_rout(),
            };
            debug_fmt::stop(out, session, report)?;
        }
        ["until" | "runtil", "if", cond @ ..] | ["until" | "runtil", cond @ ..]
            if tokens.len() > 2 || tokens.get(1).is_some_and(|&t| t == "if" || is_cond(t)) =>
        {
            let cond = Cond::parse(&cond.join(" "), session.machine())?;
            session.record_previous();
            let report = if tokens[0] == "until" {
                session.run_until_cond(&cond)
            } else {
                session.run_runtil_cond(&cond)
            };
            debug_fmt::stop(out, session, report)?;
        }
        ["until" | "runtil", at] => {
            let pc = program_pc(session, at).map_err(|error| {
                match Operand::parse_target(at, session.machine()) {
                    Ok(operand) if session.labels().get(*at).is_none() => {
                        let example = if matches!(operand, Operand::Park(_)) {
                            "Live"
                        } else {
                            "0"
                        };
                        format!("expected a comparison after '{at}' (e.g. {at} == {example})")
                    }
                    _ => error,
                }
            })?;
            session.record_previous();
            let report = if tokens[0] == "until" {
                session.run_until(pc)
            } else {
                session.run_runtil(pc)
            };
            debug_fmt::stop(out, session, report)?;
        }
        ["goto", target] => debug_marks::goto(session, out, target)?,
        ["mark" | "marks" | "unmark" | "steps" | "diff", args @ ..] => {
            debug_marks::command(session, out, tokens[0], args)?;
        }
        [command, args @ ..] if format_spec(command).is_some() => {
            print_as(session, out, command, args)?;
        }
        ["disable" | "enable", args @ ..] => toggle(session, out, tokens[0], args)?,
        ["clear", args @ ..] => session.clear_command(out, args)?,
        ["displays"] => debug_display::list(out, session)?,
        ["undisplay", id] => debug_display::remove(session, out, id)?,
        [command, args @ ..] if *command == "display" || command.starts_with("display/") => {
            debug_display::add(session, out, command, args)?;
        }
        ["p" | "print"] => return Err("print requires an operand or condition".into()),
        ["p" | "print", one] if !is_cond(one) => {
            let operand = Operand::parse_target(one, session.machine())?;
            debug_fmt::print(out, session, operand)?;
        }
        ["p" | "print", cond @ ..] => {
            let cond = Cond::parse(&cond.join(" "), session.machine())?;
            writeln!(out, "{cond} = {}", cond.holds(session.machine()))?;
        }
        ["where"] => debug_fmt::position(out, session)?,
        ["stats"] => debug_fmt::totals(out, session.totals())?,
        ["b" | "break", at] => {
            let pc = breakpoint_pc(session, at)?;
            session.add_break(pc)?;
            writeln!(out, "breakpoint at {}", debug_fmt::location(session, pc))?;
        }
        ["b" | "break", at, "if", cond @ ..] => {
            let pc = breakpoint_pc(session, at)?;
            let cond = Cond::parse(&cond.join(" "), session.machine())?;
            let text = cond.to_string();
            session.add_break_if(pc, Some(cond))?;
            let at = debug_fmt::location(session, pc);
            writeln!(out, "breakpoint at {at} if {text}")?;
        }
        ["db" | "delete", at] => {
            let pc = breakpoint_pc(session, at)?;
            if !session.delete_break(pc) {
                return Err(format!("no breakpoint at pc={pc}").into());
            }
            writeln!(
                out,
                "deleted breakpoint at {}",
                debug_fmt::location(session, pc)
            )?;
        }
        ["bl" | "breaks"] => {
            if session.breaks().is_empty() {
                writeln!(out, "no breakpoints")?;
            }
            for &pc in session.breaks() {
                write!(out, "breakpoint at {}", debug_fmt::location(session, pc))?;
                if let Some(cond) = session.break_cond(pc) {
                    write!(out, " if {cond}")?;
                }
                writeln!(out, "{}", disabled(session.break_enabled(pc)))?;
            }
        }
        ["w" | "watch", spec] => {
            let target = watch(spec)?;
            let index = session.add_watch(target)?;
            writeln!(out, "watchpoint {index}: {target}")?;
        }
        ["w" | "watch", spec, "if", cond @ ..] => {
            let target = watch(spec)?;
            let cond = Cond::parse(&cond.join(" "), session.machine())?;
            let text = cond.to_string();
            let index = session.add_watch_if(target, Some(cond))?;
            writeln!(out, "watchpoint {index}: {target} if {text}")?;
        }
        ["dw" | "unwatch", index] => {
            let index = decimal(index, "watch index")?;
            let target = session
                .unwatch(index)
                .ok_or_else(|| format!("no watchpoint {index}"))?;
            writeln!(out, "removed watchpoint {index}: {target}")?;
        }
        ["wl" | "watches"] => {
            if session.watches().is_empty() {
                writeln!(out, "no watchpoints")?;
            }
            for (index, target) in session.watches().iter().enumerate() {
                write!(out, "watchpoint {index}: {target}")?;
                if let Some(cond) = session.watch_cond(index) {
                    write!(out, " if {cond}")?;
                }
                writeln!(out, "{}", disabled(session.watch_enabled(index)))?;
            }
        }
        [command, args @ ..] if debug_inspect::handles(command) => {
            debug_inspect::command(session, out, command, args)?;
        }
        ["state"] => write!(out, "{}", trace::state(session.machine()))?,
        ["reset"] => {
            session.record_previous();
            session.reset();
            writeln!(
                out,
                "reset to {}",
                debug_fmt::location(session, session.machine().pc)
            )?;
        }
        ["help"] => write!(out, "{HELP}")?,
        [name, ..] => {
            return Err(format!("invalid command or arguments for '{name}' (see help)").into());
        }
    }
    Ok(false)
}

fn disabled(enabled: bool) -> &'static str {
    if enabled { "" } else { " [disabled]" }
}

fn toggle(
    session: &mut Session,
    out: &mut impl Write,
    command: &str,
    args: &[&str],
) -> Result<(), Box<dyn Error>> {
    let enabled = command == "enable";
    if let [target] = args
        && session.toggle_all_command(out, command, target)?
    {
        return Ok(());
    }
    match args {
        ["b" | "break", at] => {
            let pc = breakpoint_pc(session, at)?;
            if !session.set_break_enabled(pc, enabled) {
                return Err(format!("no breakpoint at pc={pc}").into());
            }
            let at = debug_fmt::location(session, pc);
            writeln!(out, "{command}d breakpoint at {at}")?;
        }
        ["w" | "watch", index] => {
            let index = decimal(index, "watch index")?;
            if !session.set_watch_enabled(index, enabled) {
                return Err(format!("no watchpoint {index}").into());
            }
            let target = session.watches()[index];
            writeln!(out, "{command}d watchpoint {index}: {target}")?;
        }
        ["d" | "display", id] => debug_display::toggle(session, out, command, id)?,
        [kind, _] => {
            return Err(format!(
                "invalid {command} kind '{kind}': expected b, break, w, watch, d or display"
            )
            .into());
        }
        _ => {
            return Err(format!(
                "usage: {command} b|break PC|LABEL, {command} w|watch INDEX or {command} d|display ID"
            )
            .into());
        }
    }
    Ok(())
}

fn format_spec(command: &str) -> Option<&str> {
    command
        .strip_prefix("p/")
        .or_else(|| command.strip_prefix("print/"))
}

fn print_as(
    session: &Session,
    out: &mut impl Write,
    command: &str,
    args: &[&str],
) -> Result<(), Box<dyn Error>> {
    let spec = format_spec(command).unwrap_or_default();
    let operand = debug_display::format_target(session, command, ("print", "p"), spec, args)?;
    debug_fmt::print_as(out, operand, operand.value(session.machine()), spec)?;
    Ok(())
}

pub(crate) fn is_cond(token: &str) -> bool {
    token.contains(['=', '<', '>', '!', '&', '|', '(', ')'])
}

pub(crate) fn decimal<T: std::str::FromStr>(text: &str, what: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("invalid {what} '{text}'"))
}

fn breakpoint_pc(session: &Session, text: &str) -> Result<u32, String> {
    let pc = session.labels().get(text).copied();
    let Some(pc) = pc else {
        let pc = eval(text, session.labels())?;
        return u32::try_from(pc).map_err(|_| format!("PC {pc} is outside program memory"));
    };
    Ok(pc)
}

pub(crate) fn program_pc(session: &Session, text: &str) -> Result<u32, String> {
    let pc = breakpoint_pc(session, text)?;
    if session.machine().prog.get(pc as usize).is_none() {
        return Err(format!("PC {pc} is outside program memory"));
    }
    Ok(pc)
}

pub(crate) fn address(text: &str) -> Result<u32, String> {
    let addr = eval(text, &Labels::new())?;
    u32::try_from(addr).map_err(|_| format!("invalid memory address '{text}'"))
}

fn watch(text: &str) -> Result<Watch, String> {
    let bracket = |prefix| text.strip_prefix(prefix).and_then(|t| t.strip_suffix(']'));
    if let Some(addr) = bracket("mem[") {
        address(addr).map(Watch::Mem)
    } else if let Some(r) = bracket("park[") {
        reg(r).map(|r| Watch::Park(r.bits() as u8))
    } else {
        reg(text)
            .map(|r| Watch::Reg(r.bits() as u8))
            .map_err(|_| format!("invalid watch '{text}': expected rN, mem[ADDR], or park[rN]"))
    }
}
