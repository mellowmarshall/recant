use std::error::Error;
use std::io::{self, Write};

use crate::asm_operand::reg;
use crate::debug::Session;
use crate::debug_cmd::{address, decimal, program_pc};
use crate::debug_fmt;
use crate::encoding::decode;
use crate::family::Family;
use crate::isa::{Instr, MNEMONICS};

#[doc = "Whether `command` is `labels`, `status`, `regs`, `mem`, `flags`, `burns`, `parks`, `io`, `ios`, `branches`, `halts`, `mems`, `swaps`, `shifts`, `alus`, `horizons`, `ins`, `outs`, `disasm` or `find`, with or without a `/FORMAT` suffix."]
pub(crate) fn handles(command: &str) -> bool {
    let name = command.split('/').next().unwrap_or_default();
    matches!(
        name,
        "labels"
            | "status"
            | "regs"
            | "mem"
            | "flags"
            | "burns"
            | "parks"
            | "io"
            | "ios"
            | "branches"
            | "halts"
            | "mems"
            | "swaps"
            | "shifts"
            | "alus"
            | "horizons"
            | "ins"
            | "outs"
            | "disasm"
            | "find"
    )
}

#[doc = "Run `labels`, `status`, `regs[/x|u|d|b]`, `mem[/x|u|d|b] [START [LEN]]`, `flags [rN]`, `burns`, `parks`, `io[/x|u|d|b]`, `ios`, `branches`, `halts`, `mems`, `swaps`, `shifts`, `alus`, `horizons`, `ins`, `outs`, `disasm [[@]PC|LABEL] [WINDOW]` or `find MNEMONIC|rN`. None of them executes steps, changes the previous state or shows displays."]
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
    let formatted = matches!(name, "regs" | "mem" | "io");
    if let Some(spec) = spec.filter(|spec| formatted && !matches!(*spec, "x" | "u" | "d" | "b")) {
        return Err(format!("invalid {name} format '/{spec}': expected /x, /u, /d or /b").into());
    }
    let spec = spec.unwrap_or("d");
    match (command, name, args) {
        ("labels", _, []) => labels(out, session)?,
        ("status", _, []) => status(out, session)?,
        (_, "regs", []) => debug_fmt::regs(out, session, spec)?,
        (_, "mem", _) if args.len() <= 2 => mem(out, session, spec, args)?,
        ("flags", _, []) => debug_fmt::flags(out, session)?,
        ("flags", _, [target]) => {
            let reg =
                reg(target).map_err(|_| format!("invalid flags target '{target}': expected rN"))?;
            let count = session.machine().park.len().min(32);
            if reg.index() >= count {
                let index = reg.index();
                let file = format!("the register file (0..{count})");
                return Err(format!("register r{index} is outside {file}").into());
            }
            debug_fmt::flag(out, session, reg)?;
        }
        ("burns", _, []) => sites(out, session, "no burns", |instr| {
            matches!(instr, Instr::Burn { .. })
        })?,
        ("parks", _, []) => sites(out, session, "no parks", |instr| {
            matches!(
                instr,
                Instr::Park { .. } | Instr::Wake { .. } | Instr::Parkz { .. } | Instr::Wakez { .. }
            )
        })?,
        (_, "io", []) => io(out, session, spec)?,
        ("ios", _, []) => sites(out, session, "no io", |instr| {
            matches!(instr, Instr::In { .. } | Instr::Out { .. })
        })?,
        ("branches", _, []) => sites(out, session, "no branches", |instr| {
            matches!(
                instr,
                Instr::Bnz { .. }
                    | Instr::Cbnz { .. }
                    | Instr::Bgtz { .. }
                    | Instr::Cbgtz { .. }
                    | Instr::Bra { .. }
                    | Instr::Cbra { .. }
                    | Instr::Swapbr { .. }
            )
        })?,
        ("halts", _, []) => sites(out, session, "no halts", |instr| {
            matches!(instr, Instr::Halt)
        })?,
        ("mems", _, []) => sites(out, session, "no memory ops", |instr| {
            matches!(instr, Instr::Exch { .. } | Instr::Mxor { .. })
        })?,
        ("swaps", _, []) => sites(out, session, "no swaps", |instr| {
            matches!(instr, Instr::Swap { .. } | Instr::Cswap { .. })
        })?,
        ("shifts", _, []) => sites(out, session, "no shifts", |instr| {
            matches!(
                instr,
                Instr::Sllx { .. } | Instr::Srlx { .. } | Instr::Rotl { .. } | Instr::Rotr { .. }
            )
        })?,
        ("alus", _, []) => sites(out, session, "no alu ops", |instr| {
            Family::of(instr) == Family::Alu
        })?,
        ("horizons", _, []) => sites(out, session, "no horizons", crate::debug::is_horizon)?,
        ("ins", _, []) => sites(out, session, "no ins", |instr| {
            matches!(instr, Instr::In { .. })
        })?,
        ("outs", _, []) => sites(out, session, "no outs", |instr| {
            matches!(instr, Instr::Out { .. })
        })?,
        ("disasm", _, _) if args.len() <= 2 => disasm(out, session, args)?,
        ("find", _, [query]) => find(out, session, query)?,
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

#[doc = "Show words around the live PC (`[]` or `[WINDOW]`) or around a target (`[@PC|@LABEL|LABEL]` or `[PC|LABEL, WINDOW]`). A lone argument that is neither `@`-prefixed nor a label is a window."]
fn disasm(out: &mut impl Write, session: &Session, args: &[&str]) -> Result<(), Box<dyn Error>> {
    let target = |text: &str| -> Result<Option<usize>, String> {
        let spec = text.strip_prefix('@').unwrap_or(text);
        if spec.is_empty() {
            return Err("expected PC or label after '@'".into());
        }
        Ok(Some(program_pc(session, spec)? as usize))
    };
    let (center, window) = match args {
        [arg] if arg.starts_with('@') || session.labels().contains_key(*arg) => (target(arg)?, 4),
        [arg] => (None, decimal(arg, "window")?),
        [at, win, ..] => (target(at)?, decimal(win, "window")?),
        [] => (None, 4),
    };
    debug_fmt::disasm_at(out, session, center, window)?;
    Ok(())
}

#[doc = "List every program word that decodes to an instruction `wanted` accepts, in ascending PC order, or `empty` when there is none."]
fn sites(
    out: &mut impl Write,
    session: &Session,
    empty: &str,
    wanted: impl Fn(Instr) -> bool,
) -> io::Result<()> {
    let mut found = false;
    for (pc, &word) in session.machine().prog.iter().enumerate() {
        if wanted(decode(word)) {
            found = true;
            let at = debug_fmt::location(session, pc as u32);
            let instruction = debug_fmt::instruction_at(session, pc as u32);
            writeln!(out, "{at} | {instruction}")?;
        }
    }
    if !found {
        writeln!(out, "{empty}")?;
    }
    Ok(())
}

#[doc = "Run `find MNEMONIC|rN`: list every program word that decodes to the mnemonic `query` names in any letter case (`ILLEGAL` included), or else every word that names the register `query` as an operand. A shift amount is not a register."]
fn find(out: &mut impl Write, session: &Session, query: &str) -> Result<(), Box<dyn Error>> {
    let mut mnemonics = MNEMONICS.iter().copied().chain(["ILLEGAL"]);
    if let Some(canonical) = mnemonics.find(|m| m.eq_ignore_ascii_case(query)) {
        let empty = format!("no matches for '{canonical}'");
        sites(out, session, &empty, |instr| instr.mnemonic() == canonical)?;
    } else if let Ok(target) = reg(query) {
        let empty = format!("no matches for '{target}'");
        sites(out, session, &empty, |instr| {
            instr.operands().contains(&target)
        })?;
    } else {
        return Err(format!(
            "unknown find target '{query}': expected an instruction mnemonic, ILLEGAL or rN"
        )
        .into());
    }
    Ok(())
}

#[doc = "Show the remaining input stream and the committed output stream, each word in the `spec` format."]
fn io(out: &mut impl Write, session: &Session, spec: &str) -> io::Result<()> {
    let machine = session.machine();
    let line = |words: &mut dyn Iterator<Item = &u32>| {
        let words: Vec<_> = words.map(|&w| debug_fmt::word_as(w, spec)).collect();
        if words.is_empty() {
            "(0): (empty)".to_string()
        } else {
            format!("({}): {}", words.len(), words.join(", "))
        }
    };
    writeln!(out, "input {}", line(&mut machine.input.iter()))?;
    writeln!(out, "output {}", line(&mut machine.output.iter()))
}
