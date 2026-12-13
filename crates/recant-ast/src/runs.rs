//! The stated results of a program: its `// run: START -> RESULT [with fuel
//! N] [with budget N] [with horizon]` lines (spec/lang/README.md, Examples). Those lines are
//! the one place an example's results are written; every test that checks
//! them (on core.bend, on R-MIR) reads them with [`runs`].
//!
//! RESULT is a store or `stop REASON` (a core.bend `Stop` name). `with
//! horizon` states that the run passes a burn, so its inverse stops with
//! `SHorizon` (R-HORIZON). Fuel and
//! budget default to core.bend's `there_back` values, [`DEFAULT_FUEL`] and
//! [`DEFAULT_BUDGET`]. A line is read strictly: every `[` has its `]`, and
//! after the result come only those options, each at most once.

/// The fuel of a run line without `with fuel N` (core.bend `there_back`).
pub const DEFAULT_FUEL: u32 = 4;
/// The iteration budget of a run line without `with budget N`.
pub const DEFAULT_BUDGET: u32 = 0;

/// The result of a run: a store, or a stop with core.bend's name for its
/// reason (`SCheck`, `SAssert`, `SFuel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The run finished with this store.
    Ok(Vec<u32>),
    /// The run stopped for this reason.
    Stop(String),
}

/// The RESULT syntax of a run line: the store as `[w0, w1, ...]` (in
/// decimal), or `stop REASON`. [`outcome`] reads it back.
impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Outcome::Ok(ws) => {
                let ws: Vec<String> = ws.iter().map(u32::to_string).collect();
                write!(f, "[{}]", ws.join(", "))
            }
            Outcome::Stop(why) => write!(f, "{STOP}{why}"),
        }
    }
}

/// The prefix of a stop result.
const STOP: &str = "stop ";

/// A run line's RESULT: a store or `stop REASON`, with nothing after it.
pub fn outcome(result: &str) -> Result<Outcome, String> {
    let (want, rest) = result_prefix(result)?;
    nothing_after(rest, "the result")?;
    Ok(want)
}

/// The RESULT at the start of `s`, and the text after it.
fn result_prefix(s: &str) -> Result<(Outcome, &str), String> {
    let s = s.trim_start();
    let Some(after) = s.strip_prefix(STOP.trim_end()) else {
        let (ws, rest) = store_prefix(s)?;
        return Ok((Outcome::Ok(ws), rest));
    };
    let (why, rest) = next_word(after);
    let named = why.starts_with(|c: char| c.is_ascii_alphabetic())
        && why.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !after.starts_with(char::is_whitespace) || !named {
        return Err(format!(
            "{s:?}: want `stop REASON` (a core.bend `Stop` name)"
        ));
    }
    Ok((Outcome::Stop(why.to_string()), rest))
}

/// One run line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The start store.
    pub start: Vec<u32>,
    /// The stated result.
    pub want: Outcome,
    /// The fuel.
    pub fuel: u32,
    /// The iteration budget.
    pub budget: u32,
    /// The run passes a burn (`with horizon`), so the inverse after it
    /// stops with `SHorizon` (R-HORIZON) instead of giving back START.
    pub horizon: bool,
}

/// A 32-bit word, decimal or `0x` hexadecimal.
pub fn word(s: &str) -> Result<u32, String> {
    let s = s.trim();
    let v = match s.strip_prefix("0x").or(s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16),
        None => s.parse(),
    };
    v.map_err(|e| format!("{s:?} is not a word: {e}"))
}

/// The word that starts a store's data memory in a run line: `[i, j] m
/// [10, 20]` is the variables `[i, j]` with the memory `[10, 20]`.
pub const MEMORY: &str = " m ";

/// A store as a run line writes it or `--store` takes it: the variables,
/// optionally followed by ` m ` and the data memory, each list bracketed
/// (`[w0, w1, ...]`) or bare (`w0,w1,...`). The flat words are the
/// variables' then the memory's (the program's variable count splits them).
/// A bracket must match, and nothing may follow a list.
pub fn store(s: &str) -> Result<Vec<u32>, String> {
    let (vars, mem) = s.split_once(MEMORY).unwrap_or((s, ""));
    Ok([list_or_bare(vars, "store")?, list_or_bare(mem, "memory")?].concat())
}

/// `n` and `noun`, plural unless `n` is 1: `1 word`, `2 words`.
pub fn count(n: usize, noun: &str) -> String {
    match n {
        1 => format!("1 {noun}"),
        n => format!("{n} {noun}s"),
    }
}

/// A flat store of a program with the variables `vars` and `memory` words
/// of declared data memory, with the memory's left-out trailing words as 0.
/// Every variable must have its word; the error (`has N words for V
/// variables; ...`, after the store's name) names the ones left out.
/// With `memory` 0 (no arrays: raw `m[e]` or no memory) the store is kept.
pub fn filled(store: &[u32], vars: &[String], memory: usize) -> Result<Vec<u32>, String> {
    if let Some(left) = vars.get(store.len()..).filter(|l| !l.is_empty()) {
        return Err(format!(
            "has {} for {}; it leaves out {}",
            count(store.len(), "word"),
            count(vars.len(), "variable"),
            left.join(" ")
        ));
    }
    let mut ws = store.to_vec();
    ws.resize(ws.len().max(vars.len() + memory), 0);
    Ok(ws)
}

impl Run {
    /// This run with its start store and end store [`filled`] to one
    /// length, the longest of the two and the declared memory: a left-out
    /// memory word is 0 at the start and must be 0 at the end.
    pub fn filled(&self, vars: &[String], memory: usize) -> Result<Run, String> {
        let end = match &self.want {
            Outcome::Ok(end) => end.len(),
            Outcome::Stop(_) => 0,
        };
        let memory = match memory {
            0 => 0,
            _ => memory.max(self.start.len().max(end).saturating_sub(vars.len())),
        };
        let want = match &self.want {
            Outcome::Ok(end) => {
                Outcome::Ok(filled(end, vars, memory).map_err(|e| format!("end store {e}"))?)
            }
            stop => stop.clone(),
        };
        Ok(Run {
            start: filled(&self.start, vars, memory).map_err(|e| format!("start store {e}"))?,
            want,
            ..self.clone()
        })
    }
}

/// The words of one list of [`store`], bracketed or bare.
fn list_or_bare(s: &str, what: &str) -> Result<Vec<u32>, String> {
    if !s.contains(['[', ']']) {
        return words(s);
    }
    let (ws, rest) = list(s, what)?;
    nothing_after(rest, &format!("the {what}"))?;
    Ok(ws)
}

/// The words of `w0, w1, ...`: none when it is blank.
pub fn words(s: &str) -> Result<Vec<u32>, String> {
    match s.trim() {
        "" => Ok(Vec::new()),
        s => s.split(',').map(word).collect(),
    }
}

/// The store at the start of `s` (its variables, then its memory if `m
/// [...]` follows), and the text after it.
fn store_prefix(s: &str) -> Result<(Vec<u32>, &str), String> {
    let (mut ws, rest) = list(s, "store")?;
    match rest.trim_start().strip_prefix(MEMORY.trim_start()) {
        Some(mem) if rest.starts_with(char::is_whitespace) => {
            let (m, rest) = list(mem, "memory")?;
            ws.extend(m);
            Ok((ws, rest))
        }
        _ => Ok((ws, rest)),
    }
}

/// The words of the list `[w0, w1, ...]` at the start of `s`, and the text
/// after its `]`. A `[` with no `]` before the next `[` or the end of the
/// text is unclosed; a `]` before any `[` is unmatched.
fn list<'a>(s: &'a str, what: &str) -> Result<(Vec<u32>, &'a str), String> {
    let s = s.trim_start();
    let Some(body) = s.strip_prefix('[') else {
        let why = if s.contains(']') {
            "unmatched `]`, "
        } else {
            ""
        };
        return Err(format!("{what} {s:?}: {why}want `[w0, w1, ...]`"));
    };
    let close = body.find(']').filter(|&c| !body[..c].contains('['));
    let Some(close) = close else {
        return Err(format!("{what} {s:?}: unclosed `[`, want `[w0, w1, ...]`"));
    };
    Ok((words(&body[..close])?, &body[close + 1..]))
}

/// The first blank-separated word of `s`, and the text after it.
fn next_word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    s.split_at(s.find(char::is_whitespace).unwrap_or(s.len()))
}

/// What a run line's options are, for the error on any other text.
const OPTIONS: &str =
    "after the result a run line takes only `with fuel N`, `with budget N` and `with horizon`";

/// `rest` is blank: nothing follows `what`.
fn nothing_after(rest: &str, what: &str) -> Result<(), String> {
    let rest = rest.trim();
    match rest {
        "" => Ok(()),
        _ if rest.starts_with(']') => Err(format!("{rest:?} after {what}: unmatched `]`")),
        _ => Err(format!("{rest:?} after {what}")),
    }
}

/// A run line's options: fuel, budget and horizon, each at most once.
fn options(mut rest: &str) -> Result<(u32, u32, bool), String> {
    let (mut fuel, mut budget, mut horizon) = (None, None, false);
    loop {
        let (with, after) = next_word(rest);
        match with {
            "" => break,
            "with" => {}
            _ if with.starts_with(']') => {
                return Err(format!("{:?}: unmatched `]`", rest.trim()));
            }
            _ => return Err(format!("unexpected {:?}: {OPTIONS}", rest.trim())),
        }
        let (key, after) = next_word(after);
        let slot = match key {
            "horizon" if horizon => return Err("`with horizon` twice".into()),
            "horizon" => {
                horizon = true;
                rest = after;
                continue;
            }
            "fuel" => &mut fuel,
            "budget" => &mut budget,
            _ => return Err(format!("unknown run option `with {key}`: {OPTIONS}")),
        };
        if slot.is_some() {
            return Err(format!("`with {key}` twice: give `with {key} N` once"));
        }
        let (n, after) = next_word(after);
        if n.is_empty() || n == "with" {
            return Err(format!("`with {key}` has no value: want `with {key} N`"));
        }
        let n = n
            .parse()
            .map_err(|e| format!("`with {key} {n}`: want `with {key} N` ({e})"))?;
        *slot = Some(n);
        rest = after;
    }
    let fuel = fuel.unwrap_or(DEFAULT_FUEL);
    Ok((fuel, budget.unwrap_or(DEFAULT_BUDGET), horizon))
}

#[doc = "A run vector with its input and expected output streams."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoRun {
    #[doc = "The store, outcome and limits."]
    pub run: Run,
    #[doc = "Words supplied before the forward run."]
    pub input: Vec<u32>,
    #[doc = "Words emitted during the forward run, even if it stops."]
    pub output: Vec<u32>,
}

fn stream<'a>(rest: &'a str, key: &str) -> Result<(Vec<u32>, &'a str), String> {
    match next_word(rest) {
        (word, after) if word == key => list(after, key),
        _ => Ok((Vec::new(), rest)),
    }
}

/// The run lines of a program's source, in order.
pub fn runs(src: &str) -> Result<Vec<Run>, String> {
    runs_with_io(src)?
        .into_iter()
        .map(|v| {
            if v.input.is_empty() && v.output.is_empty() {
                Ok(v.run)
            } else {
                Err("I/O run vectors require an engine that checks input and output".into())
            }
        })
        .collect()
}

#[doc = "Read run lines with optional in and out word lists after START and RESULT."]
pub fn runs_with_io(src: &str) -> Result<Vec<IoRun>, String> {
    let mut out = Vec::new();
    for line in src.lines().filter_map(|l| l.strip_prefix("// run:")) {
        let at = |e: String| format!("{line:?}: {e}");
        let (start, rest) = line
            .split_once("->")
            .ok_or_else(|| at("want `START -> RESULT`".into()))?;
        let (start, after) = store_prefix(start).map_err(at)?;
        let (input, after) = stream(after, "in").map_err(at)?;
        nothing_after(after, "the start store").map_err(at)?;
        let (want, rest) = result_prefix(rest).map_err(at)?;
        let (output, rest) = stream(rest, "out").map_err(at)?;
        let (fuel, budget, horizon) = options(rest).map_err(at)?;
        // a run that stops has no inverse after it, so no horizon to state
        if horizon && matches!(want, Outcome::Stop(_)) {
            return Err(at(
                "`with horizon` on a run that stops (only a run that ends passes a burn whose inverse stops)".into(),
            ));
        }
        out.push(IoRun {
            run: Run {
                start,
                want,
                fuel,
                budget,
                horizon,
            },
            input,
            output,
        });
    }
    Ok(out)
}
