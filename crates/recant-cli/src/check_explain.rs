use recant_mir::interp::{State, Stop, run_located};
use recant_mir::{ir::Dir, lower::lower_mapped, wf};
use recant_smt::machine::Code;
use recant_smt::spec_explain::{Inductive, Phase, Store, Witness};
use recant_syntax::contracts::{LoopSpec, Side, Subject, Words};
use recant_syntax::render::string;
use recant_syntax::runs::DEFAULT_FUEL;
use recant_syntax::span::{Lines, Pos, Span};

type Named = Vec<(String, u32)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Counterexample {
    kind: &'static str,
    start: Named,
    memory: Option<Vec<u32>>,
    end: Option<Named>,
    end_memory: Option<Vec<u32>>,
    entry: Option<(Named, Option<Vec<u32>>)>,
    stop: Option<Stopped>,
    steps: Option<u64>,
    fuel: Option<(u32, u32)>,
    violated: Vec<Violation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Violation {
    kind: &'static str,
    pos: Pos,
    text: String,
    before: Option<u32>,
    after: Option<u32>,
    message: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stopped {
    code: &'static str,
    message: &'static str,
    pos: Pos,
}

pub(crate) fn explain(
    sub: &Subject,
    lines: &Lines<'_>,
    proc_span: Span,
    witness: Witness<'_>,
) -> Result<Counterexample, String> {
    let result = match witness {
        Witness::Replay(start, fuel) => replay(sub, lines, proc_span, start, fuel)?,
        Witness::Induction(model) => {
            let run = if matches!(model.phase, Phase::Exit) {
                Some(replay(
                    sub,
                    lines,
                    proc_span,
                    model.entry.clone(),
                    (DEFAULT_FUEL, DEFAULT_FUEL),
                )?)
            } else {
                None
            };
            let proof = inductive(sub, lines, proc_span, model);
            run.filter(|r| r.reproduces(&proof)).unwrap_or(proof)
        }
    };
    if result.violated.is_empty() {
        return Err("the model state did not reproduce a violation".into());
    }
    Ok(result)
}

fn replay(
    sub: &Subject,
    lines: &Lines<'_>,
    proc_span: Span,
    start: Store,
    (fuel, budget): (u32, u32),
) -> Result<Counterexample, String> {
    let (module, map) = lower_mapped(&sub.program).map_err(|ds| format!("{ds:?}"))?;
    let checked = wf::check(&module).map_err(|ds| format!("{ds:?}"))?;
    let flat: Vec<u32> = start
        .words
        .iter()
        .chain(start.memory.iter().flatten())
        .copied()
        .collect();
    let state = State::flat(module.vars.len(), &flat).ok_or("the model has too few store words")?;
    let mut steps = 0;
    let end = run_located(&checked, Dir::Forward, fuel, budget, state, |_| steps += 1);
    let mut out = Counterexample::new("run", sub, &start);
    out.steps = Some(steps);
    out.fuel = Some((fuel, budget));
    match end {
        Ok(state) => {
            let end = Store {
                words: state.vars.into_iter().map(|cell| cell.w).collect(),
                memory: start.memory.as_ref().map(|_| state.mem),
            };
            out.violated = ensures(sub, lines, &start, &end);
            out.set_end(sub, end);
        }
        Err(at) => {
            let span = map
                .at(at.proc, at.site)
                .map(|s| s.span)
                .filter(|s| *s != Span::default())
                .unwrap_or(proc_span);
            out.stopped(lines, span, at.stop);
        }
    }
    Ok(out)
}

fn inductive(
    sub: &Subject,
    lines: &Lines<'_>,
    proc_span: Span,
    model: Inductive<'_>,
) -> Counterexample {
    let (kind, span) = match model.phase {
        Phase::Entry(spec) => ("loop_entry", spec.span),
        Phase::Body(spec) | Phase::Back(spec) => ("inductive_step", spec.span),
        Phase::Exit => ("inductive_exit", proc_span),
    };
    let mut out = Counterexample::new(kind, sub, &model.start);
    if !matches!(model.phase, Phase::Exit) {
        out.entry = Some((named(sub, &model.entry), model.entry.memory.clone()));
    }
    if let Some((code, guard)) = model.stop {
        out.stopped(lines, guard.unwrap_or(span), decode_stop(code));
    } else if let Some(end) = model.end {
        out.violated = match model.phase {
            Phase::Exit => ensures(sub, lines, &model.entry, &end),
            Phase::Entry(spec) => loop_clauses(sub, lines, spec, &model.entry, None, &end),
            Phase::Back(spec) => {
                loop_clauses(sub, lines, spec, &model.entry, Some(&model.start), &end)
            }
            Phase::Body(_) => Vec::new(),
        };
        if !model.stable {
            let mut v = Violation::new("stop", lines, span);
            v.message = Some("the loop return changes a park flag or a scoped slot");
            out.violated.push(v);
        }
        if !matches!(model.phase, Phase::Entry(_)) {
            out.set_end(sub, end);
        }
    }
    out
}

fn decode_stop(code: Code) -> Stop {
    match code {
        Code::Assert => Stop::Assert,
        Code::Fuel => Stop::Fuel,
        Code::Mem => Stop::Mem,
        Code::Parked => Stop::Parked,
        Code::Null => Stop::Null,
        Code::Horizon => Stop::Horizon,
    }
}

fn words<'a>(sub: &'a Subject, store: &'a Store) -> Words<'a> {
    Words {
        names: &sub.program.vars,
        words: &store.words,
        mem: store.memory.as_deref().unwrap_or_default(),
        arrays: &sub.arrays,
    }
}

fn ensures(sub: &Subject, lines: &Lines<'_>, entry: &Store, end: &Store) -> Vec<Violation> {
    let (entry, end) = (words(sub, entry), words(sub, end));
    let mut out = Vec::new();
    for c in sub.clauses.iter().filter(|c| c.side == Side::Ensures) {
        let holds = c.holds(&entry, &end);
        if holds != Some(true) {
            let mut v = Violation::new("ensures", lines, c.span);
            v.message = holds.is_none().then_some("a memory read is out of range");
            out.push(v);
        }
    }
    out
}

fn loop_clauses(
    sub: &Subject,
    lines: &Lines<'_>,
    spec: &LoopSpec,
    entry: &Store,
    start: Option<&Store>,
    end: &Store,
) -> Vec<Violation> {
    let (entry, end) = (words(sub, entry), words(sub, end));
    let mut out = Vec::new();
    for (term, &span) in spec.invariants.iter().zip(&spec.invariant_spans) {
        let holds = term.value(&end, &entry);
        if holds.is_none_or(|w| w == 0) {
            let mut v = Violation::new("invariant", lines, span);
            v.message = holds.is_none().then_some("a memory read is out of range");
            out.push(v);
        }
    }
    if let Some((term, span)) = spec.decreases.as_ref().zip(spec.decreases_span) {
        let before = start.and_then(|s| term.value(&words(sub, s), &entry));
        let after = term.value(&end, &entry);
        if after.is_none() || start.is_some() && before.zip(after).is_none_or(|(b, a)| a >= b) {
            let mut v = Violation::new("decreases", lines, span);
            v.before = before;
            v.after = after;
            v.message = (after.is_none() || before.is_none() && start.is_some())
                .then_some("a memory read is out of range");
            out.push(v);
        }
    }
    out
}

fn named(sub: &Subject, state: &Store) -> Named {
    sub.program
        .vars
        .iter()
        .zip(&state.words)
        .map(|(n, &w)| (n.text.clone(), w))
        .collect()
}

impl Counterexample {
    fn reproduces(&self, other: &Self) -> bool {
        match (&self.stop, &other.stop) {
            (Some(a), Some(b)) => a.code == b.code,
            (None, None) => self.violated.iter().any(|v| other.violated.contains(v)),
            _ => false,
        }
    }

    fn new(kind: &'static str, sub: &Subject, start: &Store) -> Self {
        Self {
            kind,
            start: named(sub, start),
            memory: start.memory.clone(),
            end: None,
            end_memory: None,
            entry: None,
            stop: None,
            steps: None,
            fuel: None,
            violated: Vec::new(),
        }
    }

    fn set_end(&mut self, sub: &Subject, end: Store) {
        self.end = Some(named(sub, &end));
        self.end_memory = end.memory;
    }

    fn stopped(&mut self, lines: &Lines<'_>, span: Span, stop: Stop) {
        let message = match stop {
            Stop::Check => "a runtime check failed",
            Stop::Assert => "an assertion failed",
            Stop::Fuel => "the run exhausted its fuel or loop budget",
            Stop::Mem => "a memory address is out of range",
            Stop::Parked => "an operation used a word with the wrong park flag",
            Stop::Null => "a zero-park operation used a nonzero word",
            Stop::Horizon => "the run tried to reverse across a horizon",
            Stop::In => "the input stream is empty",
        };
        let mut v = Violation::new("stop", lines, span);
        v.message = Some(message);
        self.stop = Some(Stopped {
            code: stop.name(),
            message,
            pos: v.pos,
        });
        self.violated.push(v);
    }

    pub(crate) fn json(&self) -> String {
        let end = self.end.as_ref().map_or_else(null, named_json);
        let step = self.steps.map_or_else(null, |n| n.to_string());
        let stop = self.stop.as_ref().map_or_else(null, |s| string(&s.human()));
        let violations = self
            .violated
            .iter()
            .map(Violation::json)
            .collect::<Vec<_>>();
        let mut fields = format!(
            "\"kind\":{},\"start\":{},\"memory\":{},\"end\":{end},\"end_memory\":{},\"stop\":{stop},\"steps\":{step},\"violated\":[{}]",
            string(self.kind),
            named_json(&self.start),
            memory_json(&self.memory),
            memory_json(&self.end_memory),
            violations.join(","),
        );
        if let Some((entry, memory)) = &self.entry {
            fields += &format!(
                ",\"entry\":{},\"entry_memory\":{}",
                named_json(entry),
                memory_json(memory)
            );
        }
        if let Some((fuel, budget)) = self.fuel {
            fields += &format!(",\"fuel\":[{fuel},{budget}]");
        }
        if let Some(s) = &self.stop {
            fields += &format!(
                ",\"stop_kind\":{},\"stop_line\":{},\"stop_col\":{}",
                string(s.code),
                s.pos.line,
                s.pos.col
            );
        }
        format!("{{{fields}}}")
    }

    pub(crate) fn human(&self) -> String {
        use std::fmt::Write;
        let mut out = format!("    counterexample ({})", self.kind);
        if let Some(steps) = self.steps {
            let _ = write!(out, ", {steps} R-MIR steps");
        }
        if let Some((fuel, budget)) = self.fuel {
            let _ = write!(out, " (fuel {fuel}, budget {budget})");
        }
        out.push('\n');
        let _ = writeln!(out, "      start: {}", named_human(&self.start));
        if let Some(mem) = self.memory.as_ref().filter(|m| !m.is_empty()) {
            let _ = writeln!(out, "      memory: {}", list(mem.iter().map(|&w| word(w))));
        }
        if let Some((entry, mem)) = &self.entry {
            let _ = writeln!(out, "      procedure entry: {}", named_human(entry));
            if let Some(mem) = mem.as_ref().filter(|m| !m.is_empty()) {
                let _ = writeln!(
                    out,
                    "      entry memory: {}",
                    list(mem.iter().map(|&w| word(w)))
                );
            }
        }
        if let Some(end) = &self.end {
            let _ = writeln!(out, "      end: {}", named_human(end));
            if self.end_memory != self.memory
                && let Some(mem) = &self.end_memory
            {
                let _ = writeln!(
                    out,
                    "      end memory: {}",
                    list(mem.iter().map(|&w| word(w)))
                );
            }
        }
        if let Some(s) = &self.stop {
            let _ = writeln!(out, "      stop: {}", s.human());
        }
        for v in &self.violated {
            let text = v.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let _ = write!(out, "      {} at {}: {text}", v.kind, v.pos);
            if let (Some(b), Some(a)) = (v.before, v.after) {
                let _ = write!(out, " ({b} -> {a})");
            }
            if let Some(message) = v.message
                && (v.kind != "stop" || self.stop.is_none())
            {
                let _ = write!(out, " ({message})");
            }
            out.push('\n');
        }
        out
    }
}

impl Stopped {
    fn human(&self) -> String {
        format!("{} at {}: {}", self.code, self.pos, self.message)
    }
}

impl Violation {
    fn new(kind: &'static str, lines: &Lines<'_>, span: Span) -> Self {
        Self {
            kind,
            pos: lines.pos(span.start),
            text: lines.text(span).to_string(),
            before: None,
            after: None,
            message: None,
        }
    }

    fn json(&self) -> String {
        let mut fields = format!(
            "\"kind\":{},\"line\":{},\"col\":{},\"text\":{}",
            string(self.kind),
            self.pos.line,
            self.pos.col,
            string(&self.text),
        );
        if self.kind == "decreases" {
            let b = self.before.map_or_else(null, |w| w.to_string());
            let a = self.after.map_or_else(null, |w| w.to_string());
            fields += &format!(",\"before\":{b},\"after\":{a}");
        }
        if let Some(m) = self.message {
            fields += &format!(",\"message\":{}", string(m));
        }
        format!("{{{fields}}}")
    }
}

fn null() -> String {
    "null".into()
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}

fn word(w: u32) -> String {
    format!("{w} ({w:#x})")
}

fn named_human(names: &Named) -> String {
    names
        .iter()
        .map(|(n, w)| format!("{n}={}", word(*w)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn named_json(names: &Named) -> String {
    let pairs = names
        .iter()
        .map(|(n, w)| format!("{}:{w}", string(n)))
        .collect::<Vec<_>>();
    format!("{{{}}}", pairs.join(","))
}

fn memory_json(memory: &Option<Vec<u32>>) -> String {
    memory
        .as_ref()
        .map_or_else(null, |m| list(m.iter().map(u32::to_string)))
}

#[cfg(test)]
mod tests;
