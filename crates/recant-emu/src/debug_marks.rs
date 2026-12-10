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
    #[doc = "Save the current step and machine as the state `diff prev` and `goto prev` use."]
    pub(crate) fn record_previous(&mut self) {
        let (step, machine) = (self.position(), self.machine().clone());
        self.previous = Some(Mark { step, machine });
    }

    #[doc = "Replace the previous state with `mark`."]
    pub(crate) fn set_previous(&mut self, mark: Mark) {
        self.previous = Some(mark);
    }

    #[doc = "The machine before the last execution command, if one ran."]
    pub(crate) fn previous(&self) -> Option<&Machine> {
        self.previous.as_ref().map(|mark| &mark.machine)
    }

    #[doc = "The step position before the last execution command, if one ran."]
    pub(crate) fn previous_step(&self) -> Option<i128> {
        self.previous.as_ref().map(|mark| mark.step)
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

#[doc = "Run `goto STEP`, `goto init`, `goto prev`, `goto now` or `goto @NAME`. `init` is step 0 and `now` is the current step. The state before the travel becomes the previous state when the travel executes at least one step or completes, which includes a completed travel of zero steps. An invalid target, or a travel that stops after zero steps such as one refused for its step limit, keeps the previous state."]
pub(crate) fn goto(
    session: &mut Session,
    out: &mut impl Write,
    target: &str,
) -> Result<(), Box<dyn Error>> {
    let step = match (target, target.strip_prefix('@')) {
        ("init", _) => 0,
        ("prev", _) => session.previous_step().ok_or("no previous state")?,
        ("now", _) => session.position(),
        (_, Some(name)) => lookup(session, name)?.step,
        (_, None) => i128::from(decimal::<u64>(target, "step number")?),
    };
    let before = Mark {
        step: session.position(),
        machine: session.machine().clone(),
    };
    let report = session.goto_position(step);
    if report.steps > 0 || report.stop == Stop::Completed {
        session.set_previous(before);
    }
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
        ("diff", []) => diff_one(session, out, "init")?,
        ("diff", [target]) => diff_one(session, out, target)?,
        ("diff", [from, to]) => diff_two(session, out, from, to)?,
        ("diff", _) => return Err(DIFF_USAGE.into()),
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

const DIFF_USAGE: &str = "invalid command or arguments for 'diff' (see help): \
                          expected diff [TARGET [TARGET]] where TARGET is init, prev, now or @NAME";

fn endpoint<'a>(session: &'a Session, target: &str) -> Result<Option<&'a Machine>, String> {
    match (target, target.strip_prefix('@')) {
        ("init", _) => Ok(Some(session.initial())),
        ("prev", _) => Ok(session.previous()),
        ("now", _) => Ok(Some(session.machine())),
        (_, Some(name)) => lookup(session, name).map(|mark| Some(&mark.machine)),
        _ => Err(DIFF_USAGE.into()),
    }
}

fn diff_one(session: &Session, out: &mut impl Write, target: &str) -> Result<(), Box<dyn Error>> {
    let Some(before) = endpoint(session, target)? else {
        writeln!(out, "no previous state to diff")?;
        return Ok(());
    };
    let empty = match target {
        "init" => "no changes from initial state".into(),
        "prev" => "no changes from previous state".into(),
        "now" => "no changes from current state".into(),
        mark => format!("no changes from mark {mark}"),
    };
    debug_fmt::diff_machines(out, before, session.machine(), &empty)?;
    Ok(())
}

fn diff_two(
    session: &Session,
    out: &mut impl Write,
    from: &str,
    to: &str,
) -> Result<(), Box<dyn Error>> {
    for target in [from, to] {
        if !matches!(target, "init" | "prev" | "now") && !target.starts_with('@') {
            return Err(DIFF_USAGE.into());
        }
    }
    let (before, after) = (endpoint(session, from)?, endpoint(session, to)?);
    let (Some(before), Some(after)) = (before, after) else {
        return Err("no previous state".into());
    };
    let empty = format!("no changes between {from} and {to}");
    debug_fmt::diff_machines(out, before, after, &empty)?;
    Ok(())
}
