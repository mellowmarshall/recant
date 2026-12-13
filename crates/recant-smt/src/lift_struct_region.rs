//! The control-flow walk of the structural lift check
//! ([`crate::lift_struct`]): the blocks of a region in step with the
//! statements, each unrolled iteration's mark ([`crate::lift_marks`]), each
//! in-place loop ([`crate::lift_loop`]), each store loop
//! ([`crate::lift_store_loop`]), the edges' copies, a conditional
//! branch's `if` with its arms walked up to the immediate post-dominator,
//! and the return. Trusted code, with the rest of the check.

use crate::lift_struct_path::{Loc, Path, RetRead, St};
use crate::llvm_ir::{Arg as LArg, Term};
use recant_ast::ast::{Stmt, StmtKind};

impl St<'_> {
    /// The blocks from `cur` up to `stop` against `stmts` (from `at`); the
    /// returned words' reads at the return.
    pub(crate) fn region(
        &mut self,
        p: &mut Path,
        mut cur: usize,
        stop: Option<usize>,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<Option<Vec<RetRead>>, String> {
        loop {
            if Some(cur) == stop {
                return Ok(None);
            }
            if let Some((head, j)) = self.marks.get(&self.f.blocks[cur].label).cloned() {
                self.mark(p, (&head, j), stmts, at)?;
            }
            if crate::lift_cfg::self_loop(self.f, cur) {
                let exit = self.in_place(p, cur, stmts, at)?;
                self.copies(p, (cur, exit), stmts, at)?;
                cur = exit;
                continue;
            }
            if let Some(sl) = self.store_loops.get(&cur).cloned()
                && self.pass != Some(cur)
            {
                cur = self.store_loop(p, &sl, stmts, at)?;
                continue;
            }
            let mut k = 0;
            while k < self.f.blocks[cur].insts.len() {
                self.wide_before(p, (cur, k), *at);
                k += self.inst(p, cur, k, stmts, at)?;
                self.wide_after(p, (cur, k), stmts, *at);
            }
            let blk = &self.f.blocks[cur];
            let target = |l: &String| {
                self.index
                    .get(l.as_str())
                    .copied()
                    .ok_or(format!("no block `%{l}`"))
            };
            match &blk.term {
                Term::Ret(xs) if stop.is_none() => {
                    let reads = xs.iter().map(|a| self.read_ret(p, a));
                    return Ok(Some(reads.collect::<Result<_, _>>()?));
                }
                Term::Beyond if stop.is_some() => {
                    self.stop(p, stmts, at)?;
                    return Ok(None);
                }
                Term::Ret(_) | Term::Beyond => {
                    return Err(format!(
                        "`%{}`: a return inside a branch, or a stop outside one",
                        blk.label
                    ));
                }
                Term::Br(l) => {
                    let t = target(l)?;
                    self.copies(p, (cur, t), stmts, at)?;
                    cur = t;
                }
                Term::CondBr(c, tl, fl) => {
                    let (t, fb) = (target(tl)?, target(fl)?);
                    let join =
                        self.ipdom[cur].ok_or(format!("`%{}`: the arms never meet", blk.label))?;
                    let fact = match c {
                        LArg::Local(n) => Some(n.clone()),
                        _ => None,
                    };
                    let (c, s) = self.cond(p, c, fact.as_deref(), stmts, at)?;
                    let StmtKind::If {
                        c: sc,
                        t: ta,
                        f: fa,
                        d,
                    } = &s.kind
                    else {
                        return Err(format!("`%{}`: the branch is not an `if`", blk.label));
                    };
                    if *sc != c || *d != c {
                        return Err(format!(
                            "`%{}`: the `if` is not on the condition",
                            blk.label
                        ));
                    }
                    let mut written = p.written.clone();
                    let mut helds = Vec::new();
                    let mut curs = Vec::new();
                    for (to, arm, taken) in [(t, ta, true), (fb, fa, false)] {
                        let mut q = p.clone();
                        if let Some(n) = &fact {
                            q.facts.push((n.clone(), taken));
                        }
                        let mut j = 0;
                        self.copies(&mut q, (cur, to), arm, &mut j)?;
                        self.region(&mut q, to, Some(join), arm, &mut j)?;
                        if j != arm.len() {
                            return Err(format!(
                                "`%{}`: an arm has statements left over",
                                blk.label
                            ));
                        }
                        written.extend(q.written);
                        if !q.stopped {
                            helds.push(q.held);
                            curs.push(q.cur);
                        }
                    }
                    p.written = written;
                    // the arms' updates in place (`crate::lift_struct_update`)
                    let ends: Vec<_> = curs.iter().collect();
                    p.cur = crate::lift_struct_update::merged(&p.cur, &ends, &c)
                        .map_err(|e| format!("`%{}`: {e}", blk.label))?;
                    // a variable holds an LLVM value after the branch when
                    // it holds it after both arms (an arm that stops
                    // reaches no join)
                    p.held = match helds.as_slice() {
                        [h] => h.clone(),
                        [t, f] => t
                            .iter()
                            .filter(|(x, v)| f.get(*x) == Some(v))
                            .map(|(x, v)| (x.clone(), v.clone()))
                            .collect(),
                        _ => return Err(format!("`%{}`: both arms stop", blk.label)),
                    };
                    for phi in &self.f.blocks[join].phis {
                        let v = self
                            .l
                            .values
                            .get(&phi.name)
                            .ok_or(format!("`%{}` has no ancilla", phi.name))?;
                        p.env.insert(phi.name.clone(), Loc::Var(v.clone()));
                    }
                    cur = join;
                }
            }
        }
    }
}
