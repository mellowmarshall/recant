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

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_cfg::inv;
use crate::lift_rules::{self, Matched, Template, below, placeholders, word as expr_word};
use crate::lift_struct_path::{Loc, Path, St, xor};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg as LArg, Func, Ins, Kind};
use crate::smtlib::{Script, Sort, and, app, eq, not, zext};
use recant_lift::ops::{self, Arg};
use recant_mir::ir::Value;
use recant_syntax::ast::{Expr, ExprKind, Stmt, StmtKind};
use std::collections::HashMap;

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
        if let Kind::Call(g, _) = &i.kind {
            self.call(p, (i, g), stmts, at)?; // `crate::lift_call`
            return Ok(1);
        }
        if let Kind::NoPanic { c, on, callee } = &i.kind {
            crate::llvm_panic::stated(self.l, &self.f.blocks[b].label, (c, *on), callee)?;
            if self.l.guarded_panics {
                self.panic_assertion(p, c, *on, stmts, at)?;
            }
            return Ok(1);
        }
        if let Some(cc) = ctpop_pair(self.f, b, k) {
            self.ctpop_cmp(p, &cc, stmts, at)?;
            return Ok(2);
        }
        let rmw = crate::lift_rmw::triple(self.f, b, k);
        if matches!(i.kind, Kind::Store { .. }) || rmw.is_some() {
            let store = if rmw.is_some() {
                &self.f.blocks[b].insts[k + 2]
            } else {
                i
            };
            let slice_store = matches!(&store.kind, Kind::Store { array, .. }
                if self.f.memory.as_ref().is_some_and(|m| m.arrays[*array].slice));
            if self.f.blocks[b].label.contains('~') && !slice_store {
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
        if !self.l.values.contains_key(name) && matches!(m.template, Template::Expr(_)) {
            let loc = self.fold_pure(p, name, &m)?;
            let lemmas = if i.width == 64 || m.args.iter().any(|(_, w)| *w == 64) {
                crate::lift_rules64::lemmas_64(i, &m, &self.bounds)
            } else {
                lift_rules::lemmas(i, &m)
            }
            .map_err(|e| format!("`%{name}`: {e}"))?;
            self.instances += 1;
            for c in lemmas {
                self.lemmas.entry(c.query.clone()).or_insert(c);
            }
            p.env.insert(name.clone(), loc);
            return Ok(1);
        }
        if !self.l.values.contains_key(name)
            && let Template::Load(base) = m.template
        {
            // Forwarded read-only run-time load (#683): only non-written arrays
            // may forward directly into the output copy (a written array's shadow
            // can change between the load and the return).
            match &i.kind {
                Kind::Load { array, .. } => {
                    let mem = self
                        .f
                        .memory
                        .as_ref()
                        .ok_or_else(|| format!("`%{name}`: load of no memory"))?;
                    if mem.arrays[*array].shadow.is_some() {
                        return Err(format!(
                            "`%{name}`: cannot forward a load of written array `{}`",
                            mem.arrays[*array].name
                        ));
                    }
                }
                _ => return Err(format!("`%{name}`: not a load")),
            }
            let eff_len = crate::lift_load::mask_len(self.f, i);
            let loc = self.fold_load(p, name, &m, base, eff_len)?;
            let lemmas =
                crate::lift_load::lemmas(self.f, i).map_err(|e| format!("`%{name}`: {e}"))?;
            self.instances += 1;
            for c in lemmas {
                self.lemmas.entry(c.query.clone()).or_insert(c);
            }
            p.env.insert(name.clone(), loc);
            return Ok(1);
        }
        let t = self.fresh(p, name)?;
        let mut map = self.operands(p, &m)?;
        // a shift by a value: its expression, or its steps
        // (`crate::lift_shift::chosen`); a division by a constant under a
        // dividend bound: its chain of fewer steps (`crate::lift_div::chosen`)
        let m = match &m.template {
            Template::Expr(e) => {
                let expr = xor(&t, lift_rules::subst(e, &|x| map.get(x).cloned()));
                crate::lift_shift::chosen(m, i.width, stmts.get(*at), &expr)
            }
            Template::Divide(steps, _) if !steps.is_empty() => {
                crate::lift_div::chosen(m, i.width, (stmts, *at, &t), &self.div_bounds)
                    .map_err(|e| format!("`%{name}`: {e}"))?
            }
            _ => m,
        };
        let mut chain: Option<(Vec<Stmt>, Expr)> = None;
        match &m.template {
            Template::Expr(e) => {
                let e = lift_rules::subst(e, &|x| map.get(x).cloned());
                let got = self.next(stmts, at, &format!("`%{name}`"))?;
                let ok = !ops::reads(&e, &t)
                    && (*got == xor(&t, e.clone())
                        || *got
                            == recant_lift::walk::update(recant_syntax::ast::UpdateOp::Add, &t, e));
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
                let eff_len = crate::lift_load::mask_len(self.f, i);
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
                bits: (steps.len() as u32 - 1) / 2,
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

/// A single-use `llvm.ctpop` immediately followed by `icmp eq 1` or
/// `icmp ult 2` (#608), read apart from `recant_lift::rmw::ctpop_cmp`.
pub struct CtpopPair<'f> {
    /// `true` for `icmp eq 1` (`ctpop.eq1`), `false` for `icmp ult 2` (`ctpop.ult2`).
    pub eq1: bool,
    /// The rule name both instructions must cite.
    pub rule: &'static str,
    /// The `ctpop` instruction (`%p`).
    pub pop: &'f Ins,
    /// The `icmp` instruction (`%q`).
    pub cmp: &'f Ins,
    /// `%p`'s name.
    pub pop_name: &'f str,
    /// `%q`'s name.
    pub cmp_name: &'f str,
    /// `ctpop`'s operand.
    pub x: &'f LArg,
}

/// The `ctpop` + `icmp` pair at instruction `k` of block `b` of `f`, if
/// `k` and `k + 1` form one.
pub fn ctpop_pair(f: &Func, b: usize, k: usize) -> Option<CtpopPair<'_>> {
    let [pop, cmp] = f.blocks[b].insts.get(k..k + 2)? else {
        return None;
    };
    let (Some(pn), Some(cn)) = (pop.name.as_deref(), cmp.name.as_deref()) else {
        return None;
    };
    let Kind::Intrinsic(op, args) = &pop.kind else {
        return None;
    };
    let [(x, _)] = args.as_slice() else {
        return None;
    };
    let Kind::Icmp {
        pred,
        w: aw,
        a,
        b: LArg::Int(rhs),
        ..
    } = &cmp.kind
    else {
        return None;
    };
    let (eq1, rule) = match (pred.as_str(), *rhs) {
        ("eq", 1) => (true, "ctpop.eq1"),
        ("ult", 2) => (false, "ctpop.ult2"),
        _ => return None,
    };
    let shape = op == "ctpop"
        && *a == LArg::Local(pn.to_string())
        && *aw == pop.width
        && cmp.width == 1
        && pop.width <= 32;
    (shape && crate::lift_rmw::uses(f, pn) == 1).then_some(CtpopPair {
        eq1,
        rule,
        pop,
        cmp,
        pop_name: pn,
        cmp_name: cn,
        x,
    })
}

impl St<'_> {
    /// Check fused `ctpop` + `icmp` pair `cc` against `stmts` (from `at`).
    fn ctpop_cmp(
        &mut self,
        p: &mut Path,
        cc: &CtpopPair<'_>,
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        for n in [cc.pop_name, cc.cmp_name] {
            let cited = self.l.rules.get(n).copied();
            if cited != Some(cc.rule) {
                return Err(format!(
                    "`%{n}`: the lifter cites {cited:?}, the rule is {}",
                    cc.rule
                ));
            }
        }
        if self.l.values.contains_key(cc.pop_name) {
            return Err(format!(
                "`%{}`: absorbed ctpop must have no ancilla",
                cc.pop_name
            ));
        }
        let t = self.fresh(p, cc.cmp_name)?;
        let xs = placeholders(&[(cc.x.clone(), cc.pop.width)]);
        let tmpl = ops::ctpop_cmp(cc.eq1, &xs[0]);
        let mut map = HashMap::new();
        if let LArg::Local(_) = cc.x {
            map.insert(lift_rules::operand(0), self.read(p, cc.x)?);
        }
        let e = lift_rules::subst(&tmpl, &|v| map.get(v).cloned());
        if *self.next(stmts, at, &format!("`%{}`", cc.cmp_name))? != xor(&t, e) {
            return Err(format!(
                "`%{}`: not its rule {}'s instance",
                cc.cmp_name, cc.rule
            ));
        }
        self.instances += 1;
        let c = ctpop_lemma(cc, ops::ctpop_cmp).map_err(|e| format!("`%{}`: {e}", cc.cmp_name))?;
        self.lemmas.entry(c.query.clone()).or_insert(c);
        p.written.insert(t.clone());
        p.held.insert(t.clone(), cc.cmp_name.to_string());
        p.env.insert(cc.cmp_name.to_string(), Loc::Var(t));
        Ok(())
    }
}

/// The QF_BV lemma of fused `ctpop` + `icmp` pair `cc` against expression
/// builder `build` (`recant_lift::ops::ctpop_cmp` in production; tests pass
/// wrong builders to prove the lemma refutes them).
pub fn ctpop_lemma(
    cc: &CtpopPair<'_>,
    build: fn(bool, &Arg) -> Expr,
) -> Result<Certificate, String> {
    let w = cc.pop.width;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: {}\nclaim: the fused R-MIR word on the zero-extended operand bits is the zero extension of the two-instruction LLVM reading's bits",
        cc.rule
    ));
    let mut env: HashMap<String, V> = HashMap::new();
    let mut words: HashMap<Value, String> = HashMap::new();
    let mut inputs = Vec::new();
    if let LArg::Local(_) = cc.x {
        let b0 = s.declare("b0", Sort::Bv(w));
        let p0 = s.declare("p0", Sort::Bool);
        let x0 = s.declare("x0", Sort::Bv(32));
        let same = app("=>", &[&not(&p0), &eq(&x0, &zext(32 - w, &b0))]);
        s.assert_named("operand_0", &and(&[same, below(&x0, w)]));
        env.insert("a0".into(), llvm_bv::value(&b0, &p0, w));
        words.insert(Value(0), x0.clone());
        inputs.push(x0);
    }
    let mut pop = cc.pop.clone();
    if let Kind::Intrinsic(_, args) = &mut pop.kind
        && let Some((a, _)) = args.first_mut()
        && matches!(a, LArg::Local(_))
    {
        *a = LArg::Local("a0".into());
    }
    pop.name = Some("p".into());
    let vp = llvm_bv::inst(&mut s, &env, &pop)?;
    env.insert("p".into(), vp);
    let mut cmp = cc.cmp.clone();
    if let Kind::Icmp { a, .. } = &mut cmp.kind {
        *a = LArg::Local("p".into());
    }
    cmp.name = Some("r".into());
    let vr = llvm_bv::inst(&mut s, &env, &cmp)?;
    let xs = placeholders(&[(cc.x.clone(), w)]);
    let got = expr_word(&build(cc.eq1, &xs[0]), &words)?;
    let premises = s.clone();
    let exact = app("=>", &[&not(&vr.poison), &eq(&got, &zext(31, &vr.bits))]);
    s.assert_named("rule_differs", &not(&and(&[exact, below(&got, 1)])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule {}", cc.rule),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}
