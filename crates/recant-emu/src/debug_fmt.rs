use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Write};

use crate::debug::{Change, RunReport, Session, StepDiff, Stop, Totals, Watch};
use crate::debug_cond::Operand;
use crate::disasm::word_text;
use crate::family::FAMILIES;
use crate::isa::Reg;
use crate::machine::{Dir, LIVE, Machine, NULL_ZERO, PEAK};

impl fmt::Display for Watch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reg(reg) => write!(f, "r{reg}"),
            Self::Mem(addr) => write!(f, "mem[{addr}]"),
            Self::Park(reg) => write!(f, "park[r{reg}]"),
        }
    }
}

pub(crate) fn park_name(word: u32) -> String {
    match word {
        LIVE => "Live".into(),
        PEAK => "Peak".into(),
        NULL_ZERO => "NullZero".into(),
        _ => format!("Invalid({word})"),
    }
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            target,
            before,
            after,
        } = *self;
        if matches!(target, Watch::Park(_)) {
            write!(f, "{target}: {} -> {}", park_name(before), park_name(after))
        } else {
            write!(f, "{target}: {} -> {}", before as i32, after as i32)
        }
    }
}

pub(crate) fn step(out: &mut impl Write, diff: StepDiff) -> io::Result<()> {
    let direction = match diff.direction {
        Dir::Forward => 'F',
        Dir::Backward => 'B',
    };
    let instruction = diff.instruction.as_deref().unwrap_or("-");
    write!(out, "{direction} pc={} {instruction}", diff.pc)?;
    if let Some(trap) = diff.trap {
        return writeln!(out, " | {trap}");
    }
    write!(out, " | pc={}", diff.next_pc)?;
    if let Some((before, after)) = diff.br {
        write!(out, " | br: {} -> {}", before as i32, after as i32)?;
    }
    for change in diff.changes {
        write!(out, " | {change}")?;
    }
    if let Some(word) = diff.input {
        write!(out, " | in: {}", word as i32)?;
    }
    if let Some(word) = diff.output {
        write!(out, " | out: {}", word as i32)?;
    }
    writeln!(out)
}

fn labels_at(session: &Session, pc: u32) -> String {
    let labels = session
        .labels()
        .iter()
        .filter_map(|(label, &at)| (at == pc).then_some(label.as_str()))
        .collect::<Vec<_>>();
    if labels.is_empty() {
        String::new()
    } else {
        format!(" ({})", labels.join(", "))
    }
}

pub(crate) fn location(session: &Session, pc: u32) -> String {
    format!("pc={pc}{}", labels_at(session, pc))
}

pub(crate) fn value(session: &Session, operand: Operand) -> String {
    let value = operand.value(session.machine());
    match operand {
        Operand::Park(_) => format!("{operand} = {}", park_name(value)),
        Operand::Pc => format!("pc = {value}{}", labels_at(session, value)),
        _ => format!("{operand} = {} (0x{value:08x})", value as i32),
    }
}

pub(crate) fn print(out: &mut impl Write, session: &Session, operand: Operand) -> io::Result<()> {
    writeln!(out, "{}", value(session, operand))
}

#[doc = "One word as hex (`x`), unsigned (`u`), binary (`b`) or signed decimal (any other `spec`)."]
pub(crate) fn word_as(value: u32, spec: &str) -> String {
    match spec {
        "x" => format!("0x{value:08x}"),
        "u" => value.to_string(),
        "b" => format!("0b{value:032b}"),
        _ => (value as i32).to_string(),
    }
}

pub(crate) fn value_as(operand: Operand, value: u32, spec: &str) -> String {
    format!("{operand} = {}", word_as(value, spec))
}

pub(crate) fn print_as(
    out: &mut impl Write,
    operand: Operand,
    value: u32,
    spec: &str,
) -> io::Result<()> {
    writeln!(out, "{}", value_as(operand, value, spec))
}

#[doc = "The step, direction, PC and instruction that `where` and `status` show."]
pub(crate) fn position_text(session: &Session) -> String {
    let machine = session.machine();
    let direction = match machine.dir {
        Dir::Forward => 'F',
        Dir::Backward => 'B',
    };
    let at = location(session, machine.pc);
    let instruction = instruction_at(session, machine.pc);
    format!(
        "step {} | {direction} {at} | {instruction}",
        session.position()
    )
}

#[doc = "Disassembly of the program word at `pc`, or a marker when `pc` is outside the program."]
pub(crate) fn instruction_at(session: &Session, pc: u32) -> String {
    let word = session.machine().prog.get(pc as usize);
    word.map_or_else(|| "<outside program>".into(), |&word| word_text(word))
}

pub(crate) fn position(out: &mut impl Write, session: &Session) -> io::Result<()> {
    writeln!(out, "{}", position_text(session))
}

pub(crate) fn diff_machines(
    out: &mut impl Write,
    before: &Machine,
    after: &Machine,
    empty_msg: &str,
) -> io::Result<()> {
    let mut lines = Vec::new();
    if before.pc != after.pc {
        lines.push(format!("pc: {} -> {}", before.pc, after.pc));
    }
    if before.br != after.br {
        lines.push(format!("br: {} -> {}", before.br as i32, after.br as i32));
    }
    let changes = |field: fn(&Machine) -> &Vec<u32>, target: fn(usize) -> Watch| {
        let pairs = field(before).iter().zip(field(after)).enumerate();
        pairs
            .filter_map(move |(i, (&old, &new))| Change::new(target(i), old, new))
            .map(|change| change.to_string())
    };
    lines.extend(changes(|m| &m.regs, |i| Watch::Reg(i as u8)));
    lines.extend(changes(|m| &m.mem, |i| Watch::Mem(i as u32)));
    lines.extend(changes(|m| &m.park, |i| Watch::Park(i as u8)));
    let words =
        |words: &mut dyn Iterator<Item = &u32>| -> Vec<i32> { words.map(|&w| w as i32).collect() };
    if before.input != after.input {
        let (old, new) = (
            words(&mut before.input.iter()),
            words(&mut after.input.iter()),
        );
        lines.push(format!("input: {old:?} -> {new:?}"));
    }
    if before.output != after.output {
        let (old, new) = (
            words(&mut before.output.iter()),
            words(&mut after.output.iter()),
        );
        lines.push(format!("output: {old:?} -> {new:?}"));
    }
    if lines.is_empty() {
        return writeln!(out, "{empty_msg}");
    }
    lines.iter().try_for_each(|line| writeln!(out, "{line}"))
}

pub(crate) fn stop(out: &mut impl Write, session: &Session, report: RunReport) -> io::Result<()> {
    let at = location(session, session.machine().pc);
    let steps = report.steps;
    match report.stop {
        Stop::Completed => writeln!(out, "stepped {steps} at {at}"),
        Stop::Limit => writeln!(out, "step limit reached after {steps} steps at {at}"),
        Stop::Start => writeln!(out, "start reached after {steps} steps at {at}"),
        Stop::Breakpoint(_) => writeln!(out, "breakpoint at {at} after {steps} steps"),
        Stop::Burn(pc) => {
            let burn = location(session, pc);
            writeln!(out, "burn at {burn} after {steps} steps | machine {at}")
        }
        Stop::Park(pc) => {
            let park = location(session, pc);
            writeln!(out, "park at {park} after {steps} steps | machine {at}")
        }
        Stop::Branch(pc) => {
            let branch = location(session, pc);
            writeln!(out, "branch at {branch} after {steps} steps | machine {at}")
        }
        Stop::Memory(pc) => {
            let memory = location(session, pc);
            writeln!(out, "memory at {memory} after {steps} steps | machine {at}")
        }
        Stop::Swap(pc) => {
            let swap = location(session, pc);
            writeln!(out, "swap at {swap} after {steps} steps | machine {at}")
        }
        Stop::Shift(pc) => {
            let shift = location(session, pc);
            writeln!(out, "shift at {shift} after {steps} steps | machine {at}")
        }
        Stop::Alu(pc) => {
            let alu = location(session, pc);
            writeln!(out, "alu at {alu} after {steps} steps | machine {at}")
        }
        Stop::Horizon(pc) => {
            let horizon = location(session, pc);
            writeln!(
                out,
                "horizon at {horizon} after {steps} steps | machine {at}"
            )
        }
        Stop::In(pc) => {
            let site = location(session, pc);
            writeln!(out, "in at {site} after {steps} steps | machine {at}")
        }
        Stop::Out(pc) => {
            let site = location(session, pc);
            writeln!(out, "out at {site} after {steps} steps | machine {at}")
        }
        Stop::Until(_) => writeln!(out, "until reached {at} after {steps} steps"),
        Stop::UntilCond(cond) => {
            writeln!(out, "until {cond} reached at {at} after {steps} steps")
        }
        Stop::Watchpoint(hits) => {
            for (index, change) in hits {
                writeln!(
                    out,
                    "watchpoint {index} at {at} after {steps} steps | {change}"
                )?;
            }
            Ok(())
        }
        Stop::Trap { pc, trap } => {
            let attempted = location(session, pc);
            writeln!(
                out,
                "stopped: {trap} at {attempted} after {steps} steps | machine {at}"
            )
        }
    }
}

pub(crate) fn regs(out: &mut impl Write, session: &Session, spec: &str) -> io::Result<()> {
    for (i, &word) in session.machine().regs.iter().take(32).enumerate() {
        let word = if i == 0 { 0 } else { word };
        writeln!(out, "r{i}={}", word_as(word, spec))?;
    }
    Ok(())
}

pub(crate) fn flags(out: &mut impl Write, session: &Session) -> io::Result<()> {
    for (i, &word) in session.machine().park.iter().take(32).enumerate() {
        writeln!(out, "park[r{i}]={}", park_name(word))?;
    }
    Ok(())
}

#[doc = "Show the park flag of `reg` as the one line `flags` prints for it."]
pub(crate) fn flag(out: &mut impl Write, session: &Session, reg: Reg) -> io::Result<()> {
    let name = park_name(session.machine().park_flag(reg));
    writeln!(out, "park[r{}]={name}", reg.index())
}

pub(crate) fn mem(out: &mut impl Write, start: usize, words: &[u32], spec: &str) -> io::Result<()> {
    if words.is_empty() {
        writeln!(out, "no data words")?;
    }
    for (i, &word) in words.iter().enumerate() {
        writeln!(out, "mem[{}]={}", start + i, word_as(word, spec))?;
    }
    Ok(())
}

#[doc = "Show the words within `window` of `center`, or of the live PC when `center` is `None`. `>` marks only the live PC."]
pub(crate) fn disasm_at(
    out: &mut impl Write,
    session: &Session,
    center: Option<usize>,
    window: usize,
) -> io::Result<()> {
    let machine = session.machine();
    let live_pc = machine.pc as usize;
    let anchor = center.unwrap_or(live_pc);
    let start = anchor.saturating_sub(window);
    let end = anchor
        .saturating_add(window)
        .saturating_add(1)
        .min(machine.prog.len());
    if center.is_none() && live_pc >= machine.prog.len() {
        writeln!(out, "pc={live_pc} is outside program memory")?;
    }
    let mut labels = BTreeMap::<usize, Vec<&str>>::new();
    for (label, &at) in session.labels() {
        let at = at as usize;
        if (start..end).contains(&at) {
            labels.entry(at).or_default().push(label);
        }
    }
    for (i, &word) in machine.prog.iter().enumerate().take(end).skip(start) {
        if let Some(names) = labels.get(&i) {
            writeln!(out, "  {}:", names.join(": "))?;
        }
        let marker = if i == live_pc { '>' } else { ' ' };
        writeln!(out, "{marker} {i}: {}", word_text(word))?;
    }
    Ok(())
}

pub(crate) fn totals(out: &mut impl Write, totals: &Totals) -> io::Result<()> {
    writeln!(out, "forward steps: {}", totals.forward)?;
    writeln!(out, "backward steps: {}", totals.backward)?;
    writeln!(out, "executed steps: {}", totals.executed())?;
    let ops: Vec<_> = FAMILIES
        .iter()
        .map(|&family| format!("{}={}", family.name(), totals.count(family)))
        .collect();
    writeln!(out, "ops: {}", ops.join(" "))
}
