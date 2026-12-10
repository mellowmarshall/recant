use std::error::Error;
use std::io::Write;

use crate::debug::{Session, Stop};
use crate::debug_cmd::decimal;
use crate::debug_fmt;
use crate::machine::Machine;

#[doc = "A named bookmark: a step position and the machine state at it."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) step: i128,
    pub(crate) machine: Machine,
}

impl Session {
    #[doc = "Save the current machine as the state `diff prev` compares against."]
    pub(crate) fn record_previous(&mut self) {
        self.previous = Some(self.machine().clone());
    }

    #[doc = "The machine before the last execution command, if one ran."]
    pub(crate) fn previous(&self) -> Option<&Machine> {
        self.previous.as_ref()
    }
}

fn valid_name(name: &str) -> Result<&str, String> {
    let mut chars = name.chars();
    let first = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if first && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Ok(name);
    }
    Err(format!(
        "invalid mark name '{name}': expected a letter or _, then letters, digits, _ or -"
    ))
}

fn lookup<'a>(session: &'a Session, name: &str) -> Result<&'a Mark, String> {
    if name.is_empty() {
        return Err("empty mark name after '@'".into());
    }
    let mark = session.marks.get(name);
    mark.ok_or_else(|| format!("no mark named '{name}'"))
}

#[doc = "Run `goto STEP` or `goto @NAME`. The previous state is recorded only when the target is valid."]
pub(crate) fn goto(
    session: &mut Session,
    out: &mut impl Write,
    target: &str,
) -> Result<(), Box<dyn Error>> {
    let step = match target.strip_prefix('@') {
        Some(name) => lookup(session, name)?.step,
        None => i128::from(decimal::<u64>(target, "step number")?),
    };
    session.record_previous();
    let report = session.goto_position(step);
    if report.stop == Stop::Completed {
        let at = debug_fmt::location(session, session.machine().pc);
        writeln!(out, "at step {} | {at}", session.position())?;
    } else {
        debug_fmt::stop(out, session, report)?;
    }
    Ok(())
}

#[doc = "Run `mark`, `marks`, `unmark`, `steps` or `diff`. None of them executes steps or changes the previous state."]
pub(crate) fn command(
    session: &mut Session,
    out: &mut impl Write,
    name: &str,
    args: &[&str],
) -> Result<(), Box<dyn Error>> {
    match (name, args) {
        ("mark", [mark]) => {
            let mark = valid_name(mark)?;
            let (step, machine) = (session.position(), session.machine().clone());
            let at = debug_fmt::location(session, machine.pc);
            session.marks.insert(mark.into(), Mark { step, machine });
            writeln!(out, "marked {mark} at step {step} | {at}")?;
        }
        ("marks", []) => {
            if session.marks.is_empty() {
                writeln!(out, "no marks")?;
            }
            for (mark, Mark { step, machine }) in &session.marks {
                let at = debug_fmt::location(session, machine.pc);
                writeln!(out, "{mark}: step {step} | {at}")?;
            }
        }
        ("unmark", [mark]) => {
            if session.marks.remove(*mark).is_none() {
                return Err(format!("no mark named '{mark}'").into());
            }
            writeln!(out, "unmarked {mark}")?;
        }
        ("steps", [] | [_]) => {
            match args.first() {
                None => {}
                Some(&"reset") => session.max_steps = session.initial_max_steps,
                Some(limit) => match decimal::<u64>(limit, "step limit")? {
                    0 => return Err("step limit must be at least 1".into()),
                    limit => session.max_steps = limit,
                },
            }
            writeln!(out, "step limit: {}", session.max_steps)?;
        }
        ("diff", []) => {
            let (before, after) = (session.initial(), session.machine());
            debug_fmt::diff_machines(out, before, after, "no changes from initial state")?;
        }
        ("diff", ["prev"]) => match session.previous() {
            None => writeln!(out, "no previous state to diff")?,
            Some(before) => {
                let empty = "no changes from previous state";
                debug_fmt::diff_machines(out, before, session.machine(), empty)?;
            }
        },
        ("diff", [mark]) if mark.starts_with('@') => {
            let mark = &mark[1..];
            let before = &lookup(session, mark)?.machine;
            let empty = format!("no changes from mark @{mark}");
            debug_fmt::diff_machines(out, before, session.machine(), &empty)?;
        }
        ("diff", _) => {
            let usage = "expected diff, diff prev or diff @NAME";
            return Err(
                format!("invalid command or arguments for 'diff' (see help): {usage}").into(),
            );
        }
        _ => {
            let usage = match name {
                "mark" => "mark NAME",
                "marks" => "marks",
                "unmark" => "unmark NAME",
                _ => "steps [N|reset]",
            };
            return Err(format!("usage: {usage}").into());
        }
    }
    Ok(())
}
