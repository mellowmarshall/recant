use std::error::Error;
use std::io::{self, Write};

use crate::debug::Session;
use crate::debug_cmd::{decimal, is_cond};
use crate::debug_cond::{Cond, Operand};
use crate::debug_fmt;

enum Shown {
    Target(Operand),
    Formatted(Operand, String),
    Cond(Cond),
}

#[doc = "One auto-display: a target, a formatted target or a condition that is shown after every navigation stop while it is enabled."]
pub(crate) struct DisplayEntry {
    shown: Shown,
    enabled: bool,
}

impl DisplayEntry {
    #[doc = "Whether this display is shown after a navigation stop."]
    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn spec(&self) -> String {
        match &self.shown {
            Shown::Target(operand) => operand.to_string(),
            Shown::Formatted(operand, spec) => format!("/{spec} {operand}"),
            Shown::Cond(cond) => cond.to_string(),
        }
    }

    fn value(&self, session: &Session) -> String {
        let machine = session.machine();
        match &self.shown {
            Shown::Target(operand) => debug_fmt::value(session, *operand),
            Shown::Formatted(operand, spec) => {
                debug_fmt::value_as(*operand, operand.value(machine), spec)
            }
            Shown::Cond(cond) => format!("{cond} = {}", cond.holds(machine)),
        }
    }
}

#[doc = "Check the arguments of a formatted `print` or `display` command and return its target. `kind` names the command family in the format error and `plain` is the unformatted command the hints point to."]
pub(crate) fn format_target(
    session: &Session,
    command: &str,
    (kind, plain): (&str, &str),
    spec: &str,
    args: &[&str],
) -> Result<Operand, String> {
    if !matches!(spec, "x" | "u" | "d" | "b") {
        return Err(format!(
            "invalid {kind} format '/{spec}': expected /x, /u, /d or /b"
        ));
    }
    if args.iter().any(|arg| is_cond(arg)) {
        return Err(format!(
            "{command} shows a value, not a condition: use {plain} COND"
        ));
    }
    let [target] = args else {
        return Err(format!(
            "{command} requires one target: rN, mem[ADDR], pc or br"
        ));
    };
    let operand = Operand::parse(target, session.machine())?;
    if operand.is_literal() {
        return Err(format!(
            "'{target}' is a literal: expected rN, mem[ADDR], pc or br"
        ));
    }
    if matches!(operand, Operand::Park(_)) {
        return Err(format!(
            "{command} cannot format the park flag {operand}: use {plain} {operand}"
        ));
    }
    Ok(operand)
}

#[doc = "Run `display TARGET|COND` or `display/x|u|d|b TARGET`. An error adds no display and uses no ID."]
pub(crate) fn add(
    session: &mut Session,
    out: &mut impl Write,
    command: &str,
    args: &[&str],
) -> Result<(), Box<dyn Error>> {
    let machine = session.machine();
    let shown = match (command.strip_prefix("display/"), args) {
        (Some(spec), _) => {
            let kinds = ("display", "display");
            let operand = format_target(session, command, kinds, spec, args)?;
            Shown::Formatted(operand, spec.into())
        }
        (None, []) => return Err("display requires an operand or condition".into()),
        (None, [one]) if !is_cond(one) => Shown::Target(Operand::parse_target(one, machine)?),
        (None, cond) => Shown::Cond(Cond::parse(&cond.join(" "), machine)?),
    };
    let entry = DisplayEntry {
        shown,
        enabled: true,
    };
    let id = session.next_display;
    let (spec, value) = (entry.spec(), entry.value(session));
    session.next_display += 1;
    session.displays.insert(id, entry);
    writeln!(out, "display {id}: {spec}\n  {id}: {value}")?;
    Ok(())
}

#[doc = "Run `displays`: list every display in ID order."]
pub(crate) fn list(out: &mut impl Write, session: &Session) -> io::Result<()> {
    if session.displays.is_empty() {
        writeln!(out, "no displays")?;
    }
    for (id, entry) in &session.displays {
        let disabled = if entry.enabled { "" } else { " [disabled]" };
        writeln!(out, "display {id}: {}{disabled}", entry.spec())?;
    }
    Ok(())
}

#[doc = "Run `undisplay ID`. The ID is not used again."]
pub(crate) fn remove(
    session: &mut Session,
    out: &mut impl Write,
    id: &str,
) -> Result<(), Box<dyn Error>> {
    let id: u64 = decimal(id, "display id")?;
    let entry = session
        .displays
        .remove(&id)
        .ok_or_else(|| format!("no display {id}"))?;
    writeln!(out, "removed display {id}: {}", entry.spec())?;
    Ok(())
}

#[doc = "Run `disable d|display ID` or `enable d|display ID`."]
pub(crate) fn toggle(
    session: &mut Session,
    out: &mut impl Write,
    command: &str,
    id: &str,
) -> Result<(), Box<dyn Error>> {
    let id: u64 = decimal(id, "display id")?;
    let entry = session
        .displays
        .get_mut(&id)
        .ok_or_else(|| format!("no display {id}"))?;
    entry.enabled = command == "enable";
    writeln!(out, "{command}d display {id}: {}", entry.spec())?;
    Ok(())
}

#[doc = "Show every enabled display in ID order after a navigation stop. Print nothing when no display is enabled."]
pub(crate) fn stops(out: &mut impl Write, session: &Session) -> io::Result<()> {
    let mut enabled = session.displays.iter().filter(|(_, entry)| entry.enabled);
    let Some(first) = enabled.next() else {
        return Ok(());
    };
    writeln!(out, "displays:")?;
    for (id, entry) in std::iter::once(first).chain(enabled) {
        writeln!(out, "  {id}: {}", entry.value(session))?;
    }
    Ok(())
}
