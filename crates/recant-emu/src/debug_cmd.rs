use std::error::Error;
use std::io::{self, BufRead, Write};

use crate::asm_operand::{Labels, eval, reg};
use crate::debug::{Session, Watch};
use crate::debug_cond::{Cond, Operand};
use crate::{debug_display, debug_fmt, debug_inspect, debug_marks, trace};

#[doc = "The debugger command summary printed by `help`."]
pub const HELP: &str = "\
s, step [N]                    step forward (default 1)
sb, step-back [N]              step backward (default 1)
c, cont                        continue forward
rc, rcont                      continue backward, stopping on return to the start
burn                           continue forward until a BURN completes
rburn                          continue backward to the BURN horizon
park                           continue forward until a PARK, WAKE, PARKZ or WAKEZ completes
rpark                          continue backward until one of those is undone
until PC|LABEL | if COND       continue forward to PC, or until COND holds
runtil PC|LABEL | if COND      continue backward to PC, or until COND holds
goto STEP|init|prev|now|@NAME  travel to step STEP from the start, to the start, the previous stop, the current step or mark NAME, ignoring breaks and watches
mark NAME                      save the step and machine state as mark NAME, replacing an old NAME
unmark NAME                    remove mark NAME
marks                          list marks by name
clear KIND                     remove every breakpoint, watch, display or mark: KIND is breaks, watches, displays, marks or all
b, break PC|LABEL [if COND]    set a breakpoint, stopping only when COND holds
db, delete PC|LABEL            remove a breakpoint
disable b|break PC|LABEL       disable a breakpoint, keeping it and its condition
enable b|break PC|LABEL        enable a disabled breakpoint
bl, breaks                     list breakpoints
w, watch TARGET [if COND]      watch rN, mem[ADDR], or park[rN], stopping only when COND holds
dw, unwatch INDEX              remove a watch by its zero-based index
disable w|watch INDEX          disable a watch, keeping its index and condition
enable w|watch INDEX           enable a disabled watch
wl, watches                    list watches
p, print TARGET|COND           show rN, mem[ADDR], park[rN], pc or br, or whether COND holds
p/x|u|d|b TARGET               show rN, mem[ADDR], pc or br as hex, unsigned, signed or binary
display TARGET|COND            show a value, or whether COND holds, after every stop
display/x|u|d|b TARGET         show rN, mem[ADDR], pc or br in that format after every stop
undisplay ID                   remove a display by its ID
disable d|display ID           disable a display, keeping its ID
enable d|display ID            enable a disabled display
displays                       list displays
where                          show the step, direction, PC and instruction
status                         show the position, step limit, previous stop and counts of breaks, watches, displays, marks and steps
labels                         list labels by PC with the instruction at each
diff [FROM [TO]]               show what changed from FROM (default init) to TO (default now): init, prev, now or @NAME
regs[/x|u|d|b]                 show registers as signed (default), hex, unsigned or binary
mem[/x|u|d|b] [START [LEN]]    show data words in that format (default first 16)
flags                          show park flags
burns                          list every BURN in the program by PC with its labels
parks                          list every PARK, WAKE, PARKZ and WAKEZ in the program by PC with its labels
io[/x|u|d|b]                   show the remaining input and the output as signed (default), hex, unsigned or binary
state                          show machine state
disasm [[@]PC|LABEL] [WINDOW]  show words within WINDOW (default 4) of the PC, or of @PC, LABEL or PC WINDOW, with > at the PC
ios                            list every IN_EXCH and OUT_COMMIT in the program by PC with its labels
branches                       list every BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA and SWAPBR in the program by PC with its labels
halts                          list every HALT in the program by PC with its labels
find MNEMONIC|rN               list every program word with that mnemonic, or ILLEGAL, or with register rN as an operand
stats                          show executed step counts by direction and family
steps [N|reset]                show the step limit per command, set it to N, or restore the startup limit
reset                          restore initial state and stats, keep breaks, watches and displays, and marks and the step limit
help                           show commands
q, quit                        exit debugger

COND compares rN, mem[ADDR], park[rN], pc, br and literals with == != < <= > >=.
Words compare as signed 32-bit values; literals are decimal or 0x hex.
Park flags compare with == or != against park[rN], Live, Peak or NullZero.
Combine comparisons with !, &&, || and ( ). until COND works without if.
bl, wl and displays mark disabled breakpoints, watches and displays with [disabled].
print/x, print/u, print/d and print/b are long forms of p/x, p/u, p/d and p/b.
A stop is the end of a step, continue, burn, park, until, goto or reset command.
Display IDs start at 1 and are not used again after undisplay.
An empty line in a terminal repeats the last step, continue, burn, park or until command.
A comment or ; alone does not repeat. goto counts steps from the start and replays
from it when a horizon such as BURN blocks a backward step.
A mark NAME starts with a letter or _ and continues with letters, digits, _ or -.
goto init travels to step 0 like goto 0, and goto now stays at the current step.
labels, status, regs and mem only inspect: they are not stops and do not change the previous state.
burns, parks and io only inspect in the same way. burns and parks list every program word that
decodes to one, reached or not. io shows the input words not yet read and the output words written.
ios, branches and halts list every matching program word by PC, reached or not, and only inspect.
disasm N alone uses N as the WINDOW: write @N, or give a WINDOW, to center on PC N. disasm only inspects.
find takes a mnemonic in any letter case, counts no shift amount as a register, and only inspects.
clear accepts b, w, d and m as short kinds. It is not a stop, does not change the previous state,
and display IDs it removes are not used again.
diff prev compares with the machine state before the last step, continue, burn, park,
until, goto or reset command, and goto prev travels to its step. A command that fails,
or a goto refused by the step limit, does not change that state.

Execution skips the breakpoint at the starting PC and checks where each step lands.
A watchpoint or breakpoint hit wins over a burn, park or until stop on the same step.
Backward continues also stop on return to the start.
Step commands select an ISA direction for the command and preserve the machine's dir field.
";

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

const REPEATABLE: [&str; 14] = [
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
        ["burn" | "rburn" | "park" | "rpark"] => {
            session.record_previous();
            let report = match tokens[0] {
                "burn" => session.run_to_burn(),
                "rburn" => session.run_to_rburn(),
                "park" => session.run_to_park(),
                _ => session.run_to_rpark(),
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
        ["flags"] => debug_fmt::flags(out, session)?,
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
