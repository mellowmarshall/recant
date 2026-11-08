//! The stated results of a program: its `// run: START -> RESULT [with fuel
//! N] [with budget N]` lines (spec/lang/README.md, Examples). Those lines are
//! the one place an example's results are written; every test that checks
//! them (on core.bend, on R-MIR) reads them with [`runs`].
//!
//! RESULT is a store or `stop REASON` (a core.bend `Stop` name). `with
//! horizon` states that the run passes a burn, so its inverse stops with
//! `SHorizon` (R-HORIZON). Fuel and
//! budget default to core.bend's `there_back` values, [`DEFAULT_FUEL`] and
//! [`DEFAULT_BUDGET`].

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

/// A run line's RESULT: a store or `stop REASON`.
pub fn outcome(result: &str) -> Result<Outcome, String> {
    let result = result.trim();
    Ok(match result.strip_prefix(STOP) {
        Some(why) => Outcome::Stop(why.trim().to_string()),
        None => Outcome::Ok(store(result)?),
    })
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

/// A store, `[w0, w1, ...]`, optionally followed by its data memory, `m
/// [m0, m1, ...]`: the flat words, the variables' then the memory's (the
/// program's variable count splits them).
pub fn store(s: &str) -> Result<Vec<u32>, String> {
    let (vars, mem) = s.split_once(MEMORY).unwrap_or((s, ""));
    let words = |s: &str| -> Result<Vec<u32>, String> {
        let inner = s.trim().trim_start_matches('[').trim_end_matches(']');
        inner
            .split(',')
            .filter(|w| !w.trim().is_empty())
            .map(word)
            .collect()
    };
    Ok([words(vars)?, words(mem)?].concat())
}

/// The run lines of a program's source, in order.
pub fn runs(src: &str) -> Result<Vec<Run>, String> {
    let mut out = Vec::new();
    for line in src.lines().filter_map(|l| l.strip_prefix("// run:")) {
        let (start, rest) = line
            .split_once("->")
            .ok_or_else(|| format!("{line:?}: want `START -> RESULT`"))?;
        let mut parts = rest.split(" with ");
        let result = parts.next().unwrap_or_default();
        let (mut fuel, mut budget, mut horizon) = (DEFAULT_FUEL, DEFAULT_BUDGET, false);
        for opt in parts {
            if opt.trim() == "horizon" {
                horizon = true;
                continue;
            }
            let n = |n: &str| n.trim().parse().map_err(|e| format!("{opt:?}: {e}"));
            match opt.trim().split_once(' ') {
                Some(("fuel", v)) => fuel = n(v)?,
                Some(("budget", v)) => budget = n(v)?,
                _ => return Err(format!("unknown run option {opt:?}")),
            }
        }
        let want = outcome(result)?;
        // a run that stops has no inverse after it, so no horizon to state
        if horizon && matches!(want, Outcome::Stop(_)) {
            return Err(format!(
                "{line:?}: `with horizon` on a run that stops (only a run that ends passes a burn whose inverse stops)"
            ));
        }
        out.push(Run {
            start: store(start)?,
            want,
            fuel,
            budget,
            horizon,
        });
    }
    Ok(out)
}
