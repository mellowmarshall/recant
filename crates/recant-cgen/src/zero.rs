#![doc = "Runs of zero checks. A local's entry and exit check is an `if` region with empty arms whose condition and assertion are a nonzero literal and `x == 0`, in either order, and `x ^= 0` sets its initial value. Large contiguous runs emit a vectorizable loop; smaller runs emit chunked OR assertions."]

use crate::shape::Node;
use crate::stmt::Body;
use crate::undo::Undo;
use crate::vars::Vars;
use recant_mir::ir::{BinOp, Dir, Expr, Instr, UpdateOp, Value};
use std::fmt::Write;

const CHUNK: usize = 64;
pub(crate) const MIN_ZERO_LOOP: usize = 64;

fn zero(e: &Expr) -> Option<Value> {
    let x = match e {
        Expr::Not(x) => x,
        Expr::Bin(BinOp::Eq, x, k) if **k == Expr::Lit(0) => x,
        _ => return None,
    };
    match &**x {
        Expr::Val(v) => Some(*v),
        _ => None,
    }
}

enum Part {
    Check(usize),
    Nothing,
}

fn part(n: &Node<'_>, vars: &Vars) -> Result<Option<Part>, String> {
    Ok(match n {
        Node::If {
            cond,
            then,
            els,
            join,
        } if then.is_empty() && els.is_empty() => {
            let word = match (cond, join) {
                (Expr::Lit(k), e) | (e, Expr::Lit(k)) if *k != 0 => zero(e),
                _ => None,
            };
            match word {
                Some(v) => Some(Part::Check(vars.get(v)?)),
                None => None,
            }
        }
        Node::Instr(Instr::Update {
            op: UpdateOp::Xor | UpdateOp::Add | UpdateOp::Sub,
            e: Expr::Lit(0),
            ..
        }) => Some(Part::Nothing),
        _ => None,
    })
}

pub(crate) fn checked_var(n: &Node<'_>, vars: &Vars) -> Result<Option<usize>, String> {
    Ok(match part(n, vars)? {
        Some(Part::Check(w)) => Some(w),
        _ => None,
    })
}

pub(crate) fn is_part(n: &Node<'_>, vars: &Vars) -> Result<bool, String> {
    Ok(part(n, vars)?.is_some())
}

#[doc = "The run of zero checks at the start of `ns`, when it starts with a check and checks at least two words: its length and its sorted unique words."]
pub(crate) fn run(
    ns: &[Node<'_>],
    start: &[Option<&Undo>],
    end: &[bool],
    vars: &Vars,
) -> Result<Option<(usize, Vec<usize>)>, String> {
    let mut words = Vec::new();
    let mut len = 0;
    for (i, n) in ns.iter().enumerate() {
        if start.get(i).is_some_and(Option::is_some) || end.get(i).copied().unwrap_or(false) {
            break;
        }
        match part(n, vars)? {
            Some(Part::Check(w)) => words.push(w),
            Some(Part::Nothing) if len > 0 => {}
            _ => break,
        }
        len += 1;
    }
    if words.len() < 2 {
        return Ok(None);
    }
    words.sort_unstable();
    words.dedup();
    Ok(Some((len, words)))
}

pub(crate) struct ThinWrapper {
    pub(crate) entry: Vec<usize>,
    pub(crate) dir: Dir,
    pub(crate) proc: usize,
    pub(crate) exit: Vec<usize>,
}

#[doc = "Match a thin wrapper whose entire body is a large entry zero-check run (`>= MIN_ZERO_LOOP` words), a single procedure call, and a trailing exit zero-check run."]
pub(crate) fn thin_wrapper(ns: &[Node<'_>], vars: &Vars) -> Result<Option<ThinWrapper>, String> {
    let Some((entry_len, entry)) = run(ns, &[], &[], vars)? else {
        return Ok(None);
    };
    if entry.len() < MIN_ZERO_LOOP || entry_len + 2 > ns.len() {
        return Ok(None);
    }
    let Node::Instr(Instr::Call { dir, proc, .. }) = ns[entry_len] else {
        return Ok(None);
    };
    let mut pos = entry_len + 1;
    while pos < ns.len() && matches!(part(&ns[pos], vars)?, Some(Part::Nothing)) {
        pos += 1;
    }
    let Some((exit_len, exit)) = run(&ns[pos..], &[], &[], vars)? else {
        return Ok(None);
    };
    if pos + exit_len != ns.len() {
        return Ok(None);
    }
    Ok(Some(ThinWrapper {
        entry,
        dir: *dir,
        proc: *proc,
        exit,
    }))
}

impl Body<'_, '_> {
    pub(crate) fn zero_checks(&mut self, words: &[usize]) {
        let mut small = Vec::new();
        let mut i = 0;
        while i < words.len() {
            let w = words[i];
            if !self.locals.has(w) && self.zero_vars.contains(&w) {
                i += 1;
                continue;
            }
            if !self.locals.has(w) {
                let mut end = i + 1;
                while end < words.len()
                    && words[end] == words[end - 1] + 1
                    && !self.locals.has(words[end])
                    && !self.zero_vars.contains(&words[end])
                {
                    end += 1;
                }
                let count = end - i;
                if count >= MIN_ZERO_LOOP {
                    self.indent();
                    let _ = writeln!(
                        self.text,
                        "{{ uint32_t rc_z = 0u; for (size_t rc_i = 0u; rc_i < {count}u; rc_i++) rc_z |= v[{w}u + rc_i]; RC_ASSERT(rc_z == 0u); }}"
                    );
                    i = end;
                    continue;
                }
            }
            small.push(w);
            i += 1;
        }
        for chunk in small.chunks(CHUNK) {
            self.indent();
            self.text.push_str("RC_ASSERT((");
            for (k, w) in chunk.iter().enumerate() {
                if k > 0 {
                    self.text.push_str(" | ");
                }
                self.locals.write_var(self.text, *w);
            }
            self.text.push_str(") == 0u);\n");
        }
    }
}
