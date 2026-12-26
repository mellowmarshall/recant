use crate::cgen_cert::CgenError;
use crate::cgen_eval::{CEval, LocalVal};
use crate::cgen_eval_ops::{SVal, ValTy};
use crate::cgen_expr::{CBinOp, CExpr, CUnOp};
use crate::cgen_parse::CAssignOp;
use crate::machine::Event;
use crate::smtlib::{Sort, and, app, lit, not, or, zext};

impl CEval<'_> {
    pub(crate) fn def(&mut self, sort: Sort, term: &str) -> String {
        self.s.define("cw", sort, term)
    }

    pub(crate) fn guard(&mut self, term: String) -> String {
        match term.as_str() {
            "true" | "false" => term,
            _ => self.s.define("cg", Sort::Bool, &term),
        }
    }

    pub(crate) fn stop(&mut self, guard: &str, (cond, code): Event) {
        let g = match cond.as_str() {
            "false" => return,
            "true" => guard.to_string(),
            _ => self.guard(and(&[guard.to_string(), cond])),
        };
        self.prior_stop = if self.prior_stop == "false" {
            g.clone()
        } else {
            self.guard(or(&[self.prior_stop.clone(), g.clone()]))
        };
        self.stops.push((g, code));
    }

    pub(crate) fn active_guard(&mut self, guard: &str) -> String {
        if self.prior_stop == "false" {
            return guard.to_string();
        }
        let no_prior = not(&self.prior_stop);
        if guard == "true" {
            self.guard(no_prior)
        } else {
            self.guard(and(&[no_prior, guard.to_string()]))
        }
    }

    pub(crate) fn require_no_ub(&mut self, guard: &str, ok: String) {
        if ok == "true" {
            return;
        }
        let active = self.active_guard(guard);
        let obl = if active == "true" {
            ok
        } else {
            app("=>", &[&active, &ok])
        };
        self.ub_checks.push(obl);
    }

    pub(crate) fn has_mem_alias_in_frame(&self) -> bool {
        self.scopes
            .iter()
            .any(|sc| sc.values().any(|v| matches!(v, LocalVal::MemAlias)))
    }

    pub(crate) fn lookup_local(&self, name: &str) -> Option<&LocalVal> {
        self.scopes.iter().rev().find_map(|sc| sc.get(name))
    }

    pub(crate) fn reserve_local(&mut self, name: &str) -> Result<(), CgenError> {
        if name == "v" || name == "rc_m" {
            return Err(CgenError::Malformed(format!(
                "local declaration shadows reserved identifier `{name}`"
            )));
        }
        let top = self.scopes.last_mut().ok_or_else(|| {
            CgenError::Malformed("local declaration outside function scope".into())
        })?;
        if top.contains_key(name) {
            return Err(CgenError::Malformed(format!(
                "duplicate local declaration `{name}` in same scope"
            )));
        }
        top.insert(name.to_string(), LocalVal::Uninit);
        Ok(())
    }

    pub(crate) fn check_mem_write_base(&self, base: Option<&str>) -> Result<(), CgenError> {
        match base {
            None => {
                if self.caller_restrict_mem > 0 || self.has_mem_alias_in_frame() {
                    return Err(CgenError::Unsupported(
                        "direct rc_m write while restrict memory alias is active".into(),
                    ));
                }
                Ok(())
            }
            Some(alias) => match self.lookup_local(alias) {
                Some(LocalVal::MemAlias) => {
                    if self.caller_restrict_mem > 0 {
                        return Err(CgenError::Unsupported(
                            "memory write inside callee while caller restrict alias is active"
                                .into(),
                        ));
                    }
                    Ok(())
                }
                Some(LocalVal::Uninit) => Err(CgenError::Malformed(format!(
                    "uninitialized local `{alias}` written in own initializer"
                ))),
                Some(LocalVal::Array(_)) => Err(CgenError::Malformed(format!(
                    "write to const local array `{alias}`"
                ))),
                Some(LocalVal::Scalar(_, _)) => Err(CgenError::Malformed(format!(
                    "indexed write to local scalar `{alias}`"
                ))),
                None => Err(CgenError::Unsupported(format!(
                    "write through non-memory pointer `{alias}`"
                ))),
            },
        }
    }

    pub(crate) fn check_mem_addr(&mut self, guard: &str, av: SVal, msize: &str) -> String {
        let in_bounds = match av.ty {
            ValTy::Bool => {
                let a32 = self.cast(av.clone(), ValTy::U32);
                app("bvult", &[&a32.term, msize])
            }
            ValTy::U32 => app("bvult", &[&av.term, msize]),
            ValTy::I32 => and(&[
                app("bvsge", &[&av.term, &lit(32, 0)]),
                app("bvult", &[&av.term, msize]),
            ]),
            ValTy::U64 => app("bvult", &[&av.term, &zext(32, msize)]),
            ValTy::I64 => and(&[
                app("bvsge", &[&av.term, &lit(64, 0)]),
                app("bvult", &[&av.term, &zext(32, msize)]),
            ]),
        };
        self.require_no_ub(guard, in_bounds);
        self.cast(av, ValTy::U32).term
    }

    pub(crate) fn read_var(&self, idx: usize) -> Result<String, CgenError> {
        self.v
            .get(idx)
            .cloned()
            .ok_or_else(|| CgenError::Malformed(format!("store index v[{idx}] out of bounds")))
    }

    pub(crate) fn read_mem(&mut self, guard: &str, av: SVal) -> Result<String, CgenError> {
        let Some(m) = self.mem.clone() else {
            return Err(CgenError::Malformed(
                "C memory read without data memory".into(),
            ));
        };
        let addr = self.check_mem_addr(guard, av, &m.size);
        Ok(app("select", &[&m.array, &addr]))
    }

    pub(crate) fn read_local_scalar(&self, name: &str) -> Result<SVal, CgenError> {
        match self.lookup_local(name) {
            Some(LocalVal::Scalar(v, _)) => Ok(v.clone()),
            Some(LocalVal::Uninit) => Err(CgenError::Malformed(format!(
                "uninitialized local `{name}` read in own initializer"
            ))),
            Some(LocalVal::Array(_)) => Err(CgenError::Malformed(format!(
                "local array `{name}` used as scalar"
            ))),
            Some(LocalVal::MemAlias) => Err(CgenError::Malformed(format!(
                "memory pointer alias `{name}` used as scalar"
            ))),
            None => Err(CgenError::Unsupported(format!(
                "unknown C local variable `{name}`"
            ))),
        }
    }

    pub(crate) fn read_local_elem(&self, name: &str, idx: usize) -> Result<SVal, CgenError> {
        match self.lookup_local(name) {
            Some(LocalVal::Array(arr)) => arr.get(idx).cloned().ok_or_else(|| {
                CgenError::Malformed(format!("local array `{name}[{idx}]` out of bounds"))
            }),
            Some(LocalVal::Uninit) => Err(CgenError::Malformed(format!(
                "uninitialized local `{name}` indexed in own initializer"
            ))),
            Some(LocalVal::Scalar(_, _)) => Err(CgenError::Malformed(format!(
                "local scalar `{name}` indexed as array"
            ))),
            Some(LocalVal::MemAlias) => Err(CgenError::Malformed(format!(
                "memory pointer alias `{name}` read as local array"
            ))),
            None => Err(CgenError::Unsupported(format!(
                "unknown C local array `{name}`"
            ))),
        }
    }

    pub(crate) fn check_u32_compound_i64(
        &mut self,
        guard: &str,
        cur: &SVal,
        op: CAssignOp,
        rv: &SVal,
    ) {
        if cur.ty == ValTy::U32
            && rv.ty == ValTy::I64
            && matches!(op, CAssignOp::Add | CAssignOp::Sub)
        {
            let cur_i64 = self.cast(cur.clone(), ValTy::I64);
            let bin = if op == CAssignOp::Add {
                CBinOp::Add
            } else {
                CBinOp::Sub
            };
            self.check_signed_arith(guard, bin, &cur_i64, rv);
        }
    }

    pub(crate) fn assign_local_scalar(
        &mut self,
        guard: &str,
        name: &str,
        op: CAssignOp,
        rv: SVal,
    ) -> Result<(), CgenError> {
        let mut found = None;
        for (depth, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(val) = scope.get(name) {
                match val {
                    LocalVal::Scalar(cur, true) => {
                        found = Some((depth, cur.clone()));
                        break;
                    }
                    LocalVal::Scalar(_, false) => {
                        return Err(CgenError::Malformed(format!(
                            "assignment to const local `{name}`"
                        )));
                    }
                    LocalVal::Uninit => {
                        return Err(CgenError::Malformed(format!(
                            "assignment to uninitialized local `{name}`"
                        )));
                    }
                    LocalVal::Array(_) => {
                        return Err(CgenError::Malformed(format!(
                            "assignment to local array `{name}`"
                        )));
                    }
                    LocalVal::MemAlias => {
                        return Err(CgenError::Malformed(format!(
                            "assignment to memory pointer alias `{name}`"
                        )));
                    }
                }
            }
        }
        let Some((depth, cur)) = found else {
            return Err(CgenError::Unsupported(format!(
                "assignment to unknown C local `{name}`"
            )));
        };
        if !matches!(cur.ty, ValTy::U32 | ValTy::U64) {
            return Err(CgenError::Unsupported(format!(
                "assignment to non-unsigned local `{name}`"
            )));
        }
        self.check_u32_compound_i64(guard, &cur, op, &rv);
        let ty = cur.ty;
        let r = self.cast(rv, ty);
        let mask = if ty == ValTy::U64 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        let (next_term, next_k) = match op {
            CAssignOp::Set => (r.term, r.known.map(|x| x & mask)),
            CAssignOp::Add => (
                app("bvadd", &[&cur.term, &r.term]),
                cur.known
                    .zip(r.known)
                    .map(|(a, b)| a.wrapping_add(b) & mask),
            ),
            CAssignOp::Sub => (
                app("bvsub", &[&cur.term, &r.term]),
                cur.known
                    .zip(r.known)
                    .map(|(a, b)| a.wrapping_sub(b) & mask),
            ),
            CAssignOp::Xor => (
                app("bvxor", &[&cur.term, &r.term]),
                cur.known.zip(r.known).map(|(a, b)| (a ^ b) & mask),
            ),
            CAssignOp::And => (
                app("bvand", &[&cur.term, &r.term]),
                cur.known.zip(r.known).map(|(a, b)| (a & b) & mask),
            ),
            CAssignOp::Or => (
                app("bvor", &[&cur.term, &r.term]),
                cur.known.zip(r.known).map(|(a, b)| (a | b) & mask),
            ),
        };
        let def_term = self.def(ty.sort(), &next_term);
        self.scopes[depth].insert(
            name.to_string(),
            LocalVal::Scalar(
                SVal {
                    term: def_term,
                    ty,
                    known: next_k,
                },
                true,
            ),
        );
        Ok(())
    }

    pub(crate) fn learn_eq_consts(&mut self, e: &CExpr) {
        match e {
            CExpr::Binary(CBinOp::Ne, a, b) if is_zero_lit(b) => self.learn_eq_consts(a),
            CExpr::Binary(CBinOp::Ne, a, b) if is_zero_lit(a) => self.learn_eq_consts(b),
            CExpr::Binary(CBinOp::Eq, a, b) => {
                if let Some(k) = as_u32_lit(b) {
                    if let CExpr::Var(idx) = &**a
                        && *idx < self.v_const.len()
                    {
                        self.v_const[*idx] = Some(k);
                    } else if k == 0 {
                        self.learn_or_zeros(a);
                    }
                } else if let Some(k) = as_u32_lit(a) {
                    if let CExpr::Var(idx) = &**b
                        && *idx < self.v_const.len()
                    {
                        self.v_const[*idx] = Some(k);
                    } else if k == 0 {
                        self.learn_or_zeros(b);
                    }
                } else if let (CExpr::Local(t), CExpr::Binary(CBinOp::Ne, lhs, rhs)) = (&**b, &**a)
                    && is_zero_lit(rhs)
                    && self.read_local_scalar(t).ok().and_then(|v| v.known) == Some(1)
                {
                    self.learn_eq_consts(lhs);
                } else if let (CExpr::Local(t), CExpr::Binary(CBinOp::Ne, lhs, rhs)) = (&**a, &**b)
                    && is_zero_lit(rhs)
                    && self.read_local_scalar(t).ok().and_then(|v| v.known) == Some(1)
                {
                    self.learn_eq_consts(lhs);
                }
            }
            CExpr::Cast(_, inner) => self.learn_eq_consts(inner),
            CExpr::Unary(CUnOp::Not, inner) => {
                if let CExpr::Var(idx) = &**inner
                    && *idx < self.v_const.len()
                {
                    self.v_const[*idx] = Some(0);
                }
            }
            CExpr::Binary(CBinOp::LogAnd, a, b) => {
                self.learn_eq_consts(a);
                self.learn_eq_consts(b);
            }
            _ => {}
        }
    }

    fn learn_or_zeros(&mut self, e: &CExpr) {
        match e {
            CExpr::Var(idx) if *idx < self.v_const.len() => self.v_const[*idx] = Some(0),
            CExpr::Binary(CBinOp::Or, a, b) => {
                self.learn_or_zeros(a);
                self.learn_or_zeros(b);
            }
            _ => {}
        }
    }
}

fn is_zero_lit(e: &CExpr) -> bool {
    matches!(e, CExpr::Lit(lit) if lit.val == 0)
}

fn as_u32_lit(e: &CExpr) -> Option<u32> {
    match e {
        CExpr::Lit(lit) => u32::try_from(lit.val).ok(),
        _ => None,
    }
}
