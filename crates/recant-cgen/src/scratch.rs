#![doc = "Local scalar scratch promotion for leaf procedures whose entry zero checks cover large sets of variables that are all restored before exit."]

use crate::footprint::Facts;
use crate::shape::Node;
use crate::undo::Undo;
use crate::vars::Vars;
use recant_mir::ir::{Expr, Instr, UpdateOp};
use std::collections::BTreeSet;
use std::fmt::Write;

const MIN_LOCAL_SCRATCH: usize = 17;

pub(crate) struct Locals {
    promoted: BTreeSet<usize>,
}

impl Locals {
    pub(crate) fn none() -> Locals {
        Locals {
            promoted: BTreeSet::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn from_slice(vars: &[usize]) -> Locals {
        Locals {
            promoted: vars.iter().copied().collect(),
        }
    }

    pub(crate) fn has(&self, var: usize) -> bool {
        self.promoted.contains(&var)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.promoted.iter().copied()
    }

    pub(crate) fn write_var(&self, out: &mut String, var: usize) {
        if self.has(var) {
            let _ = write!(out, "rc_l{var}");
        } else {
            let _ = write!(out, "v[{var}]");
        }
    }

    pub(crate) fn var_name(&self, var: usize) -> String {
        if self.has(var) {
            format!("rc_l{var}")
        } else {
            format!("v[{var}]")
        }
    }

    pub(crate) fn load64(&self, [lo, hi]: [usize; 2]) -> String {
        if hi == lo + 1 && !self.has(lo) && !self.has(hi) {
            format!("rc_get64(v + {lo})")
        } else {
            format!("rc_w64({}, {})", self.var_name(lo), self.var_name(hi))
        }
    }

    pub(crate) fn store64(&self, [lo, hi]: [usize; 2], value: &str) -> String {
        if hi == lo + 1 && !self.has(lo) && !self.has(hi) {
            format!("rc_put64(v + {lo}, {value});")
        } else {
            format!(
                "{} = (uint32_t)({value}); {} = (uint32_t)(({value}) >> 32);",
                self.var_name(lo),
                self.var_name(hi)
            )
        }
    }
}

fn is_pure_leaf(ns: &[Node<'_>]) -> bool {
    ns.iter().all(|n| match n {
        Node::Instr(Instr::Update { .. } | Instr::Swap { .. }) => true,
        Node::Instr(_) => false,
        Node::If { then, els, .. } => is_pure_leaf(then) && is_pure_leaf(els),
        Node::Loop { .. } => false,
    })
}

fn is_noop_update(n: &Node<'_>) -> bool {
    matches!(
        n,
        Node::Instr(Instr::Update {
            op: UpdateOp::Xor | UpdateOp::Add | UpdateOp::Sub,
            e: Expr::Lit(0),
            ..
        })
    )
}

fn collect_expr_vars(e: &Expr, vars: &Vars, out: &mut BTreeSet<usize>) -> Result<(), String> {
    let mut bad = None;
    e.each_value(&mut |v| match vars.get(v) {
        Ok(k) => {
            out.insert(k);
        }
        Err(why) => bad = Some(why),
    });
    if let Some(why) = bad {
        return Err(why);
    }
    Ok(())
}

fn collect_refs(ns: &[Node<'_>], vars: &Vars, out: &mut BTreeSet<usize>) -> Result<(), String> {
    for n in ns {
        if is_noop_update(n) {
            continue;
        }
        match n {
            Node::Instr(Instr::Update { src, e, .. }) => {
                out.insert(vars.get(*src)?);
                collect_expr_vars(e, vars, out)?;
            }
            Node::Instr(Instr::Swap { src, .. }) => {
                out.insert(vars.get(src.0)?);
                out.insert(vars.get(src.1)?);
            }
            Node::Instr(_) => {}
            Node::If {
                cond,
                then,
                els,
                join,
            } => {
                collect_expr_vars(cond, vars, out)?;
                collect_expr_vars(join, vars, out)?;
                collect_refs(then, vars, out)?;
                collect_refs(els, vars, out)?;
            }
            Node::Loop { .. } => {}
        }
    }
    Ok(())
}

pub(crate) struct Plan {
    pub(crate) entry_end: usize,
    pub(crate) exit_start: usize,
    pub(crate) locals: Locals,
}

pub(crate) fn analyze(
    facts: &Facts,
    vars: &Vars,
    ns: &[Node<'_>],
    pairs: &[Undo],
) -> Result<Option<Plan>, String> {
    if ns.len() < 4 || !is_pure_leaf(ns) {
        return Ok(None);
    }
    let mut start: Vec<Option<&Undo>> = vec![None; ns.len()];
    let mut end = vec![false; ns.len()];
    for u in pairs {
        start[u.at] = Some(u);
        for k in u.end..u.end + u.end_len {
            end[k] = true;
        }
    }
    let Some((entry_end, entry_words)) = crate::zero::run(ns, &start, &end, vars)? else {
        return Ok(None);
    };
    if entry_words.len() < MIN_LOCAL_SCRATCH || entry_end >= ns.len() {
        return Ok(None);
    }
    let mut exit_start = ns.len();
    for k in (entry_end..ns.len()).rev() {
        if start[k].is_some() || end[k] {
            break;
        }
        if crate::zero::is_part(&ns[k], vars)? {
            exit_start = k;
        } else {
            break;
        }
    }
    if exit_start <= entry_end {
        return Ok(None);
    }
    let mut candidates: BTreeSet<usize> = entry_words.into_iter().collect();
    let mut covered: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); ns.len()];
    for u in pairs {
        if !u.check.is_empty()
            || !u.mem.is_empty()
            || u.at < entry_end
            || u.end + u.end_len > exit_start
        {
            continue;
        }
        for &w in &u.vars {
            if candidates.contains(&w) {
                for slot in &mut covered[u.at..u.end + u.end_len] {
                    slot.insert(w);
                }
            }
        }
    }
    let mut written = BTreeSet::new();
    for (k, node) in ns.iter().enumerate().take(exit_start).skip(entry_end) {
        if is_noop_update(node) {
            continue;
        }
        written.clear();
        facts.writes_of(vars, node, &mut written);
        for &w in &written {
            if !covered[k].contains(&w) {
                candidates.remove(&w);
            }
        }
    }
    let mut referenced = BTreeSet::new();
    collect_refs(&ns[entry_end..exit_start], vars, &mut referenced)?;
    candidates.retain(|w| referenced.contains(w));
    if candidates.len() < MIN_LOCAL_SCRATCH {
        return Ok(None);
    }
    Ok(Some(Plan {
        entry_end,
        exit_start,
        locals: Locals {
            promoted: candidates,
        },
    }))
}
