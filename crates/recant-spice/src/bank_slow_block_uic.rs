//! Complete-OP `.ic` + `tran ... uic` restarts for [`crate::bank_slow_block_seg`]
//! (issue #803).
//!
//! When a restart deck carries `.ic` on ~2,700 state nodes and runs `tran`
//! without `uic`, ngspice's Sparse 1.3 chooses a dense pivot order during the
//! transient DC operating point (`37,546` vs `6,577` fill-ins) and keeps it for
//! the entire segment. Capturing the exact `t = 0` operating point (all voltage
//! nodes, including algebraic midpoints, 0 V meter nodes, and ideal-source
//! nodes) into `.ic` and running `tran <tstep> <tstop> 0 <tmax> uic` keeps the
//! sparse pivot order while matching the non-`uic` trajectory to sub-µV.

use std::collections::{BTreeMap, BTreeSet};

use crate::bank_cosim_coupled::Banked;
use crate::bank_slow_block_seg as seg;
use crate::deck::Tools;
use crate::devices;
use crate::s2lal_tran::{Run, TRAN_ABSTOL};

/// Initial `tstep` passed to `tran <tstep> <tstop> 0 <tmax> uic` (s).
/// Under `uic`, ngspice omits `t = 0` and writes its first point at
/// `tstep / 100` (`1e-16 s` = `100 as`). On the real trapped+ballast 8-phase
/// deck (`abstol = 1e-15`), `1e-14` sits `5×` above the `2e-15` cliff with
/// `17×` margin below the `1e-6 V` restart-jump gate (`5.81e-8 V` bank); if
/// [`crate::s2lal_tran::steered_uic`] widens `tstep` by `5×` (`5e-14`,
/// `time[0] = 500 as`) on an initial-timepoint abort (`#805`), the margin is
/// still `~3.4×` (`~2.9e-7 V` bank) and the consumer jump gate still enforces
/// `<= 1e-6 V`.
pub const UIC_TSTEP: f64 = 1e-14;

/// Maximum allowed discrepancy between the captured `t = 0` operating point
/// and the listed restart `.ic` values (V).
pub const MAX_OP_DRIFT: f64 = 1e-6;

/// Store-key tag version for complete-OP `uic` restarts.
/// `v2` emits the self-consistent all-OP `.ic` vector (`#805`) rather than
/// mixing `given` and OP voltages (`v1`), preserving KVL across `0 V`
/// current-meter sources under `uic`.
pub const KEY_TAG: &str = "uic-op v2";

/// Whether a segment uses complete-OP `uic`: only when opted in and restarting
/// from a prior segment state (`state.is_some()`). Segment 0 ignores the flag.
pub const fn active(uic_restart: bool, has_state: bool) -> bool {
    uic_restart && has_state
}

const OP_BEGIN: &str = "recant-op-begin";
const OP_END: &str = "recant-op-end";

/// Whether `low` (lowercased, inline `;` comment stripped) contains `kw`
/// preceded by start-of-line or delimiter (`whitespace`, `,`, `(`, `+`, `-`,
/// `*`, `/`) and followed by optional ASCII whitespace and `follow`.
fn has_kw_before(low: &str, kw: &str, follow: char) -> bool {
    let bytes = low.as_bytes();
    let mut start = 0;
    while let Some(rel) = low[start..].find(kw) {
        let pos = start + rel;
        let boundary = pos == 0
            || matches!(
                bytes[pos - 1],
                b' ' | b'\t' | b',' | b'(' | b'+' | b'-' | b'*' | b'/' | b'='
            );
        let rest = low[pos + kw.len()..].trim_start();
        if boundary && rest.starts_with(follow) {
            return true;
        }
        start = pos + kw.len();
    }
    false
}

/// Reject deck constructs whose initial state is not fully captured by node
/// voltage `.ic` lines or whose semantics depend on `tstep`: `L`, `K`, `T`,
/// `O`, `U`, `A`, `S`, `W` elements, device-level `IC=`, `PULSE(` sources, and
/// `ddt(` / `idt(` behavioral terms. External `.include`/`.lib` files (which
/// carry only device `.model` cards here) are not scanned.
pub fn check_deck(body: &str) -> Result<(), String> {
    for (idx, raw) in body.lines().enumerate() {
        let line = raw.trim_start();
        if line.is_empty() || line.starts_with(['*', '.']) {
            continue;
        }
        let code = line.split_once(';').map_or(line, |(head, _)| head).trim();
        if code.is_empty() {
            continue;
        }
        let line_no = idx + 1;
        if !code.starts_with('+') {
            let first = code
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase())
                .unwrap_or(' ');
            if matches!(first, 'L' | 'K' | 'T' | 'O' | 'U' | 'A' | 'S' | 'W') {
                return Err(format!(
                    "uic restart forbids `{first}` element on line {line_no}: {code}"
                ));
            }
        }
        let low = code.to_ascii_lowercase();
        if has_kw_before(&low, "ic", '=') {
            return Err(format!(
                "uic restart forbids device `IC=` on line {line_no}: {code}"
            ));
        }
        if has_kw_before(&low, "pulse", '(') {
            return Err(format!(
                "uic restart forbids `PULSE` source on line {line_no}: {code}"
            ));
        }
        if has_kw_before(&low, "ddt", '(') || has_kw_before(&low, "idt", '(') {
            return Err(format!(
                "uic restart forbids stateful `ddt`/`idt` expression on line {line_no}: {code}"
            ));
        }
    }
    Ok(())
}

/// Build the 1-point `t = 0` initial-transient operating-point capture deck.
/// Uses the same header, `.options abstol`, and body as the restart deck, with
/// `set num_threads={threads}` before `reset`, no `save` line, and sentinel
/// markers around `print allv`.
pub fn op_deck(tools: &Tools, r: &Run, threads: usize, body: &str) -> String {
    format!(
        "{}.options abstol={TRAN_ABSTOL:e}\n{body}{}",
        devices::header(tools, r.title, r.temp, r.vdd),
        devices::control(
            tools,
            &format!(
                "set num_threads={threads}\nreset\noption numdgt=12\nstop after 1\n\
tran {:e} {:e} 0 {:e}\nset numdgt=15\necho\necho {OP_BEGIN}\nprint allv\necho {OP_END}\n",
                r.tmax, r.tstop, r.tmax
            )
        )
    )
}

/// Parse all `name = value` voltage lines strictly between [`OP_BEGIN`] and
/// [`OP_END`]. Fails closed on missing sentinels, empty capture, malformed or
/// multi-row table lines, `#branch` / `time` entries, duplicate nodes, or
/// non-finite values.
pub fn parse_op(out: &str) -> Result<Vec<(String, f64)>, String> {
    // On >1 s runs ngspice writes a `\r`-terminated `Reference value : ...`
    // progress update without `\n`, which can prefix the next `stdout` line.
    fn clean(l: &str) -> &str {
        l.rsplit('\r').next().unwrap_or(l).trim()
    }
    let mut lines = out.lines();
    let Some(_) = lines.by_ref().find(|l| clean(l) == OP_BEGIN) else {
        let tail: Vec<&str> = out
            .lines()
            .filter(|l| {
                !l.contains("code model")
                    && !l.contains("couldn't be loaded")
                    && !l.starts_with(": /usr/lib")
            })
            .rev()
            .take(20)
            .collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!(
            "missing `{OP_BEGIN}` sentinel in ngspice OP output:\n{}",
            tail.join("\n")
        ));
    };
    let mut seen = BTreeSet::new();
    let mut nodes = Vec::new();
    let mut closed = false;
    for raw in lines {
        let line = clean(raw);
        if line == OP_END {
            closed = true;
            break;
        }
        if line.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            return Err(format!("unexpected line in ngspice OP capture: {line:?}"));
        };
        let name = lhs.trim().to_ascii_lowercase();
        if name.is_empty()
            || name == "time"
            || name.ends_with("#branch")
            || name.chars().any(char::is_whitespace)
        {
            return Err(format!("invalid voltage node `{name}` in OP capture"));
        }
        let val: f64 = rhs
            .trim()
            .parse()
            .map_err(|e| format!("bad voltage for `{name}` ({rhs:?}): {e}"))?;
        if !val.is_finite() {
            return Err(format!("non-finite OP voltage for `{name}`: {val}"));
        }
        if !seen.insert(name.clone()) {
            return Err(format!("duplicate voltage node `{name}` in OP capture"));
        }
        nodes.push((name, val));
    }
    if !closed {
        return Err(format!("missing `{OP_END}` sentinel in ngspice OP output"));
    }
    if nodes.is_empty() {
        return Err("empty voltage set in ngspice OP capture".into());
    }
    Ok(nodes)
}

/// Validate `op` (all captured `t = 0` voltage nodes) against `given` (listed
/// restart `.ic` nodes) within [`MAX_OP_DRIFT`], and rewrite `body`'s `.ic`
/// lines with the self-consistent all-OP voltage vector (one entry per node).
///
/// Emitting `op` values for every node matches the exact `t = 0` Initial
/// Transient Solution of non-`uic` `tran` and preserves KVL across `0 V`
/// current-meter sources (`Vbal*`, etc.) so `tran ... uic` does not abort at
/// `time = 1e-16` (`#805`). Returns `(complete_deck_body, max_op_drift_v)`.
pub fn merge_ic(
    body: &str,
    given: &[(String, f64)],
    op: &[(String, f64)],
) -> Result<(String, f64), String> {
    if op.is_empty() {
        return Err("empty voltage set in OP capture".into());
    }
    let mut op_map = BTreeMap::new();
    let mut all_op = Vec::with_capacity(op.len());
    for (n, v) in op {
        let low = n.to_ascii_lowercase();
        if !v.is_finite() {
            return Err(format!("non-finite OP voltage for `{low}`: {v}"));
        }
        if op_map.insert(low.clone(), *v).is_some() {
            return Err(format!("duplicate voltage node `{low}` in OP capture"));
        }
        all_op.push((low, *v));
    }
    let mut given_set = BTreeSet::new();
    let mut max_drift: f64 = 0.0;
    for (n, v) in given {
        let low = n.to_ascii_lowercase();
        if !v.is_finite() {
            return Err(format!("non-finite given `.ic` voltage for `{low}`: {v}"));
        }
        if !given_set.insert(low.clone()) {
            return Err(format!("duplicate given `.ic` node `{low}`"));
        }
        let Some(&op_v) = op_map.get(&low) else {
            return Err(format!("OP capture missed listed state node `{low}`"));
        };
        max_drift = max_drift.max((op_v - *v).abs());
    }
    if !max_drift.is_finite() || max_drift > MAX_OP_DRIFT {
        return Err(format!(
            "OP capture drifted {max_drift:e} V from listed `.ic` (limit {MAX_OP_DRIFT:e} V)"
        ));
    }
    Ok((seg::restart(body, &all_op), max_drift))
}

/// Build the full listed restart `.ic` vector: `state` plus the zeroed ballast
/// gate-energy integrators (`egp<ph>`, `egn<ph>`) when a ballast is present.
pub fn given_state(
    state: &[(String, f64)],
    rails: &[Banked],
    has_ballast: bool,
) -> Vec<(String, f64)> {
    let mut given = state.to_vec();
    if has_ballast {
        for r in rails {
            given.push((format!("egp{}", r.ph), 0.0));
            given.push((format!("egn{}", r.ph), 0.0));
        }
    }
    given
}

/// Guard `body`, run the 1-point `t = 0` OP capture through `ngspice::run`,
/// verify OP fidelity against `given`, and return the deck body with complete
/// `.ic` lines ready for [`crate::s2lal_tran::steered_uic`].
pub fn complete_deck(
    tools: &Tools,
    r: &Run,
    threads: usize,
    body: &str,
    given: &[(String, f64)],
) -> Result<(String, f64), String> {
    check_deck(body)?;
    let deck = op_deck(tools, r, threads, body);
    let out = crate::ngspice::run(&tools.ngspice, &tools.lib_dir, &deck)
        .map_err(|e| format!("uic OP capture failed: {e}"))?;
    let op = parse_op(&out)?;
    merge_ic(body, given, &op)
}
