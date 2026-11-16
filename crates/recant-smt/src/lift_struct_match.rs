//! The per-instruction rule match of the structural lift check
//! ([`crate::lift_struct`]): each instruction matched to its rule
//! ([`crate::lift_rules`]), the rule the lifter cites checked, its statement
//! checked as the rule's template on the operands' reads into the value's
//! fresh ancilla, or as an update in place (`crate::lift_struct_update`;
//! a division: its steps on two fresh scratch ancillas, the
//! copy, the steps undone; a shift by a value: its steps into the
//! value's ancilla and one of no value, `crate::lift_shift`), and the
//! instance's lemmas kept. Trusted code,
//! with the rest of the check.

use crate::lift_cfg::inv;
use crate::lift_rules::{self, Matched, Template};
use crate::lift_struct_path::{Loc, Path, St, xor};
use crate::llvm_ir::Kind;
use recant_lift::ops;
use recant_syntax::ast::{Expr, ExprKind, Stmt, StmtKind};

/// Template step `s` with its placeholders renamed by `to`.
pub(crate) fn renamed(s: &Stmt, to: &dyn Fn(&str) -> Option<Expr>) -> Result<Stmt, String> {
    match &s.kind {
        StmtKind::Update { op, x, e } => {
            let x = match to(&x.text).map(|e| e.kind) {
                Some(ExprKind::Var(v)) => v.text,
                _ => return Err(format!("`{}` is not renamed", x.text)),
            };
            Ok(recant_lift::walk::update(*op, &x, lift_rules::subst(e, to)))
        }
        _ => Err("a template step is not an update".into()),
    }
}

impl St<'_> {
    /// Instruction `k` of block `b` against `stmts` (from `at`): the
    /// instructions it takes (three or five for a read-modify-write,
    /// `crate::lift_rmw`).
    pub(crate) fn inst(
        &mut self,
        p: &mut Path,
        b: usize,
        k: usize,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<usize, String> {
        let i = &self.f.blocks[b].insts[k];
        if let Kind::NoPanic { c, on, callee } = &i.kind {
            crate::llvm_panic::stated(self.l, &self.f.blocks[b].label, (c, *on), callee)?;
            return Ok(1);
        }
        let rmw = crate::lift_rmw::triple(self.f, b, k);
        if matches!(i.kind, Kind::Store { .. }) || rmw.is_some() {
            if self.f.blocks[b].label.contains('~') {
                // an unrolled iteration's copy (`<label>~<j>`,
                // `crate::llvm_unroll`): no history word per iteration yet
                // (#423); the lifter refuses it too
                return Err("a store in an unrolled loop's iteration".into());
            }
            if rmw.is_some() {
                self.rmw(p, (b, k), stmts, at)?; // `crate::lift_rmw`
                return Ok(3);
            }
            self.store(p, i, stmts, at)?; // `crate::lift_store`
            return Ok(1);
        }
        let Some(name) = &i.name else {
            return Ok(1); // llvm.assume: a precondition of the reading
        };
        let m: Matched = lift_rules::matched(i).map_err(|e| format!("`%{name}`: {e}"))?;
        let cited = self.l.rules.get(name).copied();
        if cited != Some(m.rule.name) {
            return Err(format!(
                "`%{name}`: the lifter cites {cited:?}, the rule is {}",
                m.rule.name
            ));
        }
        if self.straight(p, (i, name, &m), stmts.get(*at))? {
            *at += 1;
            return Ok(1);
        }
        let t = self.fresh(p, name)?;
        let mut map = self.operands(p, &m)?;
        // a shift by a value: its expression, or its steps
        // (`crate::lift_shift::chosen`)
        let m = match &m.template {
            Template::Expr(e) => {
                let expr = xor(&t, lift_rules::subst(e, &|x| map.get(x).cloned()));
                crate::lift_shift::chosen(m, i.width, stmts.get(*at), &expr)
            }
            _ => m,
        };
        let mut chain: Option<(Vec<Stmt>, Expr)> = None;
        match &m.template {
            Template::Expr(e) => {
                let e = lift_rules::subst(e, &|x| map.get(x).cloned());
                let ok = !ops::reads(&e, &t)
                    && *self.next(stmts, at, &format!("`%{name}`"))? == xor(&t, e);
                if !ok {
                    return Err(format!(
                        "`%{name}`: not its rule {}'s instance",
                        m.rule.name
                    ));
                }
            }
            Template::Shift(steps) => {
                self.shifted(p, (name, &m), steps, (&t, map), (stmts, at))?;
            }
            Template::Divide(steps, result) => {
                let n = steps.len();
                let got = stmts.get(*at..*at + n).unwrap_or(&[]);
                for (st, tm) in got.iter().zip(steps) {
                    let (StmtKind::Update { x, .. }, StmtKind::Update { x: px, .. }) =
                        (&st.kind, &tm.kind)
                    else {
                        return Err(format!("`%{name}`: a division step is not an update"));
                    };
                    let s = &x.text;
                    if let Some(v) = map.get(&px.text) {
                        if *v != ops::var(s) {
                            return Err(format!("`%{name}`: scratch `{s}` is not its step's"));
                        }
                        continue;
                    }
                    // an ancilla of no value, distinct from the operands
                    // and from the other scratch (every division's steps
                    // end with their scratch 0 again: their inverse)
                    let bad = !self.ancillas.contains(s)
                        || p.written.contains(s)
                        || self.value_vars.contains(s)
                        || map.values().any(|v| ops::reads(v, s));
                    if bad {
                        return Err(format!(
                            "`%{name}`: scratch `{s}` is not a fresh scratch ancilla"
                        ));
                    }
                    map.insert(px.text.clone(), ops::var(s));
                    self.scratch.insert(s.clone());
                }
                let to = |x: &str| map.get(x).cloned();
                let fwd: Vec<Stmt> = steps
                    .iter()
                    .map(|s| renamed(s, &to))
                    .collect::<Result<_, _>>()?;
                let mut want = fwd.clone();
                want.push(xor(&t, lift_rules::subst(result, &to)));
                want.extend(inv(&fwd)?);
                if stmts.get(*at..*at + want.len()) != Some(&want[..]) {
                    return Err(format!(
                        "`%{name}`: not its rule {}'s instance",
                        m.rule.name
                    ));
                }
                *at += want.len();
                if !fwd.is_empty() {
                    // the chain and its divisor, as this instance states them
                    let b = lift_rules::placeholders(&m.args).remove(1).e;
                    chain = Some((fwd, lift_rules::subst(&b, &to)));
                }
            }
            Template::Load(base) => {
                let eff_len = match &i.kind {
                    crate::llvm_ir::Kind::Load { array, len, .. }
                        if self.f.memory.as_ref().is_none_or(|mem| {
                            !self
                                .f
                                .slices
                                .iter()
                                .any(|s| s.ptr == mem.arrays[*array].name)
                        }) =>
                    {
                        *len
                    }
                    _ => 0,
                };
                let x = lift_rules::placeholders(&m.args).remove(0).e;
                let x = lift_rules::subst(&x, &|v| map.get(v).cloned());
                let want = recant_lift::rules::load(&t, (*base, eff_len), x.clone());
                let ok =
                    !ops::reads(&x, &t) && *self.next(stmts, at, &format!("`%{name}`"))? == want;
                if !ok {
                    return Err(format!("`%{name}`: not its rule load's instance"));
                }
            }
        }
        self.instances += 1;
        let lemmas = match m.template {
            Template::Load(_) => crate::lift_load::lemmas(self.f, i),
            _ if i.width == 64 || m.args.iter().any(|(_, w)| *w == 64) => {
                crate::lift_rules64::lemmas_64(i, &m, &self.bounds)
            }
            _ => lift_rules::lemmas(i, &m),
        };
        let lemmas = lemmas.map_err(|e| format!("`%{name}`: {e}"))?;
        if let Some((steps, divisor)) = chain {
            // the lemmas of the same `Matched` value whose template the
            // steps are (`lift_div::lemmas`, through `lift_rules::lemmas`)
            self.chains.push(crate::rmir_div::Chain {
                steps,
                divisor,
                width: i.width,
                lemmas: lemmas.clone(),
            });
        }
        for c in lemmas {
            self.lemmas.entry(c.query.clone()).or_insert(c);
        }
        p.written.insert(t.clone());
        p.held.insert(t.clone(), name.clone());
        p.env.insert(name.clone(), Loc::Var(t));
        Ok(1)
    }
}
