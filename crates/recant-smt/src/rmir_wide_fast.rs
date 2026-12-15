//! Direct fast-skip forward and undo summaries for closed, pure-scalar
//! multi-word walks (`crate::rmir_wide`, #1730).
//!
//! When a walk has all external values planned (`part.closed`), at least 32
//! instructions, and every non-output written variable (`internal`) is never
//! read or written anywhere in `main` outside the walk and its inverse, all
//! internal ancillas of the walk are summarized by one fresh 32-bit tag `wa`
//! forward and restored to `0` under the end-state guard `g` (or a fresh 32-bit
//! tag `wu` if `g` fails) on undo. Sharing one fresh `wa` forward and one fresh
//! `wu` on undo across all `internal` ancillas is sound because `is_private`
//! guarantees zero external reads or writes, every private ancilla starts at
//! `0`, only the walk's inverse reads it (checking `cur == end` for `g`, which
//! is syntactically identical across private ancillas when uncorrupted), and
//! every goal on it is `= 0` or `= start`: if a real run violates any goal (on
//! outputs, on a dirty private ancilla when the inverse fails or `g` fails, or
//! on an external variable), there is a valuation of the fresh tags `wa`/`wu`
//! violating the same goal, so `unsat` remains sound while avoiding
//! multi-thousand-stage BV blowup.

use crate::rmir::EncodeError;
use crate::rmir_block::{Slots, advance, reads, touched};
use crate::rmir_div::{By, var_level};
use crate::rmir_wide::{Ends, Groups, Lowered, starts};
use crate::rmir_word::{Known, Words};
use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, zext};
use recant_mir::ir::{Instr, Link, Module, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Branch-join mux for store words; when `dedup` is true (active `rmir_wide`
/// summaries), shares one `(define-fun w ...)` across identical `(a, b)` pairs.
pub(crate) fn join_words(
    s: &mut Script,
    known: &mut Known,
    g0: &str,
    a0: &[String],
    a1: &[String],
    dedup: bool,
) -> Vec<String> {
    let mut seen: HashMap<(&String, &String), String> = HashMap::new();
    a0.iter()
        .zip(a1)
        .map(|(a, b)| {
            if a == b {
                return a.clone();
            }
            if dedup && let Some(w) = seen.get(&(a, b)) {
                return w.clone();
            }
            let w = s.define("w", Sort::Bv(32), &ite(g0, a, b));
            if let (Some(fa), Some(fb)) = (known.flags.get(a), known.flags.get(b)) {
                known.flags.insert(w.clone(), ite(g0, fa, fb));
            }
            if dedup {
                seen.insert((a, b), w.clone());
            }
            w
        })
        .collect()
}

/// Output store variables written by walk `w` (`wraps` indexes into `code`).
pub(crate) fn output_vars(code: &[Instr], wraps: &[(usize, usize)]) -> Option<BTreeSet<usize>> {
    let mut out = BTreeSet::new();
    for &(at, _) in wraps {
        let Instr::Update { dst, .. } = code.get(at)? else {
            return None;
        };
        if !out.insert(dst.0 as usize) {
            return None;
        }
    }
    Some(out)
}

/// True when every non-output written variable (`internal`) is in `zero`, not
/// in `outputs`, and never read or written in `module.main` outside occurrences
/// of `code` and `inverse`.
pub(crate) fn is_private(
    module: &Module,
    outputs: &[usize],
    code: &[Instr],
    inverse: &[Instr],
    written: &[usize],
    zero: &[usize],
    out_vars: &BTreeSet<usize>,
) -> bool {
    let zero_set: HashSet<usize> = zero.iter().copied().collect();
    let internal: HashSet<usize> = written
        .iter()
        .copied()
        .filter(|v| !out_vars.contains(v))
        .collect();
    if internal.is_empty()
        || !internal.iter().all(|v| zero_set.contains(v))
        || outputs.iter().any(|v| internal.contains(v))
    {
        return false;
    }
    let pos_of = |slots: &[Value], v: Value| slots.iter().position(|s| *s == v);
    let cond_uses = |link: &Link, slots: &[Value]| match link {
        Link::Fork(f) => reads(&f.cond)
            .into_iter()
            .any(|v| pos_of(slots, v).is_some_and(|k| internal.contains(&k))),
        _ => false,
    };
    for blk in &module.main.blocks {
        let head_slots = blk.head.values();
        if cond_uses(&blk.head, &head_slots.to_vec()) {
            return false;
        }
        let mut at = head_slots.to_vec();
        let vcode: Vec<Option<Instr>> = blk
            .body
            .iter()
            .map(|i| {
                let v = var_level(&at, i);
                advance(&mut at, i);
                v
            })
            .collect();
        let mut slots = head_slots.to_vec();
        let mut j = 0usize;
        while j < blk.body.len() {
            let skip = if starts(&vcode, j, code) {
                code.len()
            } else if starts(&vcode, j, inverse) {
                inverse.len()
            } else {
                0
            };
            if skip > 0 {
                for instr in &blk.body[j..j + skip] {
                    advance(&mut slots, instr);
                }
                j += skip;
                continue;
            }
            let instr = &blk.body[j];
            if touched(instr)
                .into_iter()
                .any(|v| pos_of(&slots, v).is_some_and(|k| internal.contains(&k)))
            {
                return false;
            }
            advance(&mut slots, instr);
            j += 1;
        }
        if cond_uses(&blk.tail, &slots) {
            return false;
        }
    }
    true
}

impl Groups {
    /// Whether walk `k` is eligible for direct fast-skip summary.
    pub(crate) fn is_fast(&self, k: usize) -> bool {
        self.list[k].fast
    }

    /// Fast forward summary for a closed, private pure-scalar walk whose guard
    /// is syntactically true (all inputs 32-bit, all `zero` vars `(_ bv0 32)`).
    pub(crate) fn try_run_fast(
        &self,
        k: usize,
        s: &mut Script,
        known: &mut Known,
        (proc, env, slots): (&str, &mut HashMap<Value, String>, &mut Slots),
        (j, body): (usize, &[Instr]),
    ) -> Result<Option<usize>, EncodeError> {
        let c: &Lowered = &self.list[k];
        if !c.fast {
            return Ok(None);
        }
        let part = self.parts[c.group].as_ref().expect("a kept group");
        let malformed = |msg: &str| EncodeError::Malformed {
            proc: proc.to_string(),
            msg: msg.to_string(),
        };
        let zero_lit = lit(32, 0);
        let words = Words {
            proc,
            env,
            flags: &known.flags,
        };
        if c.ins.iter().any(|(_, w)| *w < 32) {
            return Ok(None);
        }
        for v in &c.zero {
            if words.read(slots.vals[*v])? != zero_lit {
                return Ok(None);
            }
        }
        let mut xs = Vec::with_capacity(c.ins.len());
        for (e, _) in &c.ins {
            let e = crate::rmir_div::mapped(e, &|v| slots.vals.get(v.0 as usize).copied())
                .ok_or_else(|| malformed("a group's input reads no live value"))?;
            xs.push(words.expr(&e)?);
        }
        let mut out_word: HashMap<usize, String> = HashMap::new();
        for &(at, o) in &c.wraps {
            let Instr::Update { dst, .. } = c.code[at] else {
                return Ok(None);
            };
            let var = dst.0 as usize;
            if out_word.contains_key(&var) {
                return Ok(None);
            }
            let out = &part.outs[o];
            let args: Vec<&str> = out.deps.iter().map(|d| xs[*d].as_str()).collect();
            let f = app(&crate::llvm_scall::uf(&out.uf), &args);
            let word = match out.width {
                32 => f,
                w => zext(32 - w, &f),
            };
            out_word.insert(var, word);
        }
        let start: Vec<(usize, String)> = c
            .touched
            .iter()
            .map(|v| Ok((*v, words.read(slots.vals[*v])?)))
            .collect::<Result<_, EncodeError>>()?;
        for v in &c.written {
            env.remove(&slots.vals[*v]);
        }
        for instr in &body[j..j + c.code.len()] {
            slots.advance(instr);
        }
        let mut shared_wa: Option<String> = None;
        for &v in &c.written {
            let w = match out_word.remove(&v) {
                Some(expr) => {
                    self.mark(k);
                    s.define("w", Sort::Bv(32), &expr)
                }
                None => shared_wa
                    .get_or_insert_with(|| s.fresh("wa", Sort::Bv(32)))
                    .clone(),
            };
            env.insert(slots.vals[v], w);
        }
        let end: Vec<(usize, String)> = c
            .touched
            .iter()
            .map(|v| {
                Ok((
                    *v,
                    env.get(&slots.vals[*v])
                        .cloned()
                        .ok_or_else(|| malformed("missing end word"))?,
                ))
            })
            .collect::<Result<_, EncodeError>>()?;
        known.walks.insert(k, (start, end));
        self.ran(By::Group);
        Ok(Some(j + c.code.len()))
    }

    /// Fast undo summary for a closed, private pure-scalar walk's inverse.
    pub(crate) fn try_undo_fast(
        &self,
        k: usize,
        s: &mut Script,
        known: &Known,
        (proc, env, slots): (&str, &mut HashMap<Value, String>, &mut Slots),
        (j, body, (start, end)): (usize, &[Instr], &Ends),
    ) -> Result<usize, EncodeError> {
        let c = &self.list[k];
        let words = Words {
            proc,
            env,
            flags: &known.flags,
        };
        let mut seen = HashSet::new();
        let mut same = Vec::new();
        for (v, w) in end {
            let cur = words.read(slots.vals[*v])?;
            if cur != *w {
                let term = eq(&cur, w);
                if seen.insert(term.clone()) {
                    same.push(term);
                }
            }
        }
        let g = match same.is_empty() {
            true => "true".to_string(),
            false => s.define("g", Sort::Bool, &and(&same)),
        };
        for v in &c.written {
            env.remove(&slots.vals[*v]);
        }
        for instr in &body[j..j + c.inverse.len()] {
            slots.advance(instr);
        }
        let out_vars = output_vars(&c.code, &c.wraps).unwrap_or_default();
        let mut shared_undo: Option<String> = None;
        for (v, w_start) in start.iter().filter(|(v, _)| c.written.contains(v)) {
            let w = match (g.as_str(), out_vars.contains(v)) {
                ("true", _) => w_start.clone(),
                (_, false) => shared_undo
                    .get_or_insert_with(|| {
                        let wu = s.fresh("wu", Sort::Bv(32));
                        s.define("w", Sort::Bv(32), &ite(&g, w_start, &wu))
                    })
                    .clone(),
                (_, true) => {
                    let wu = s.fresh("wu", Sort::Bv(32));
                    s.define("w", Sort::Bv(32), &ite(&g, w_start, &wu))
                }
            };
            env.insert(slots.vals[*v], w);
            self.mark(k);
        }
        self.ran(By::Undo);
        Ok(j + c.inverse.len())
    }
}
