use crate::cgen_cert::CgenError;
use crate::cgen_eval::{CEval, LocalVal};
use crate::cgen_eval_ub::eval_lit;
use crate::cgen_expr::{CBinOp, CExpr, CType, CUnOp, PtrBase};
use crate::smtlib::{Sort, and, app, eq, extract, ite, lit, mul, not, or, sext, zext};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValTy {
    Bool,
    U32,
    I32,
    U64,
    I64,
}

#[derive(Clone, Debug)]
pub(crate) struct SVal {
    pub(crate) term: String,
    pub(crate) ty: ValTy,
    pub(crate) known: Option<u64>,
}

impl ValTy {
    pub(crate) fn from_ctype(c: CType) -> Self {
        match c {
            CType::Int => ValTy::I32,
            CType::U32 => ValTy::U32,
            CType::I32 => ValTy::I32,
            CType::U64 => ValTy::U64,
            CType::I64 => ValTy::I64,
        }
    }

    pub(crate) fn width(self) -> u32 {
        match self {
            ValTy::Bool => 1,
            ValTy::U32 | ValTy::I32 => 32,
            ValTy::U64 | ValTy::I64 => 64,
        }
    }

    pub(crate) fn is_signed(self) -> bool {
        matches!(self, ValTy::I32 | ValTy::I64)
    }

    pub(crate) fn sort(self) -> Sort {
        match self {
            ValTy::Bool => Sort::Bool,
            ValTy::U32 | ValTy::I32 => Sort::Bv(32),
            ValTy::U64 | ValTy::I64 => Sort::Bv(64),
        }
    }
}

fn common_ty(a: ValTy, b: ValTy) -> ValTy {
    match (a, b) {
        (ValTy::U64, _) | (_, ValTy::U64) => ValTy::U64,
        (ValTy::I64, _) | (_, ValTy::I64) => ValTy::I64,
        (ValTy::U32, _) | (_, ValTy::U32) => ValTy::U32,
        _ => ValTy::I32,
    }
}

impl CEval<'_> {
    pub(crate) fn to_bool(&self, v: &SVal) -> (String, Option<bool>) {
        let term = match v.ty {
            ValTy::Bool => v.term.clone(),
            ValTy::U32 | ValTy::I32 => not(&eq(&v.term, &lit(32, 0))),
            ValTy::U64 | ValTy::I64 => not(&eq(&v.term, &lit(64, 0))),
        };
        (term, v.known.map(|x| x != 0))
    }

    pub(crate) fn cast(&mut self, v: SVal, dst: ValTy) -> SVal {
        if v.ty == dst {
            return v;
        }
        let (term, known) = match (v.ty, dst) {
            (_, ValTy::Bool) => {
                let (b, k) = self.to_bool(&v);
                (b, k.map(u64::from))
            }
            (ValTy::Bool, ValTy::U32 | ValTy::I32) => (
                ite(&v.term, &lit(32, 1), &lit(32, 0)),
                v.known.map(|x| u64::from(x != 0)),
            ),
            (ValTy::Bool, ValTy::U64 | ValTy::I64) => (
                ite(&v.term, &lit(64, 1), &lit(64, 0)),
                v.known.map(|x| u64::from(x != 0)),
            ),
            (ValTy::U32 | ValTy::I32, ValTy::U32 | ValTy::I32) => {
                (v.term, v.known.map(|x| x & 0xffff_ffff))
            }
            (ValTy::U64 | ValTy::I64, ValTy::U64 | ValTy::I64) => (v.term, v.known),
            (ValTy::U32, ValTy::U64 | ValTy::I64) => {
                (zext(32, &v.term), v.known.map(|x| x & 0xffff_ffff))
            }
            (ValTy::I32, ValTy::U64 | ValTy::I64) => (
                sext(32, &v.term),
                v.known.map(|x| (x as u32 as i32 as i64) as u64),
            ),
            (ValTy::U64 | ValTy::I64, ValTy::U32 | ValTy::I32) => {
                (extract(31, 0, &v.term), v.known.map(|x| x & 0xffff_ffff))
            }
        };
        SVal {
            term,
            ty: dst,
            known,
        }
    }

    pub(crate) fn eval_expr(&mut self, guard: &str, e: &CExpr) -> Result<SVal, CgenError> {
        match e {
            CExpr::Lit(n) => eval_lit(*n),
            CExpr::Var(idx) => {
                let term = self.read_var(*idx)?;
                let known = self.v_const.get(*idx).copied().flatten().map(u64::from);
                Ok(SVal {
                    term,
                    ty: ValTy::U32,
                    known,
                })
            }
            CExpr::Mem(addr) => {
                if self.caller_restrict_mem > 0 || self.has_mem_alias_in_frame() {
                    return Err(CgenError::Unsupported(
                        "direct rc_m read while restrict memory alias is active".into(),
                    ));
                }
                let a = self.eval_expr(guard, addr)?;
                let term = self.read_mem(guard, a)?;
                Ok(SVal {
                    term,
                    ty: ValTy::U32,
                    known: None,
                })
            }
            CExpr::Local(name) => self.read_local_scalar(name),
            CExpr::Index(name, idx_expr) => match self.lookup_local(name).cloned() {
                Some(LocalVal::MemAlias) => {
                    if self.caller_restrict_mem > 0 {
                        return Err(CgenError::Unsupported(
                            "memory read inside callee while caller restrict alias is active"
                                .into(),
                        ));
                    }
                    let a = self.eval_expr(guard, idx_expr)?;
                    let term = self.read_mem(guard, a)?;
                    Ok(SVal {
                        term,
                        ty: ValTy::U32,
                        known: None,
                    })
                }
                Some(LocalVal::Array(_)) => {
                    let CExpr::Lit(n) = &**idx_expr else {
                        return Err(CgenError::Unsupported(format!(
                            "dynamic index into local array `{name}`"
                        )));
                    };
                    if n.long == 1 {
                        return Err(CgenError::Unsupported(
                            "platform-dependent C long literal suffix is outside the modeled fragment"
                                .into(),
                        ));
                    }
                    let idx = usize::try_from(n.val)
                        .map_err(|_| CgenError::Malformed(format!("index {} too large", n.val)))?;
                    self.read_local_elem(name, idx)
                }
                Some(LocalVal::Uninit) => Err(CgenError::Malformed(format!(
                    "uninitialized local `{name}` indexed in own initializer"
                ))),
                Some(LocalVal::Scalar(_, _)) => Err(CgenError::Malformed(format!(
                    "local scalar `{name}` indexed as array"
                ))),
                None => Err(CgenError::Unsupported(format!(
                    "unknown C local array `{name}`"
                ))),
            },
            CExpr::Get64 { base, offset } => {
                let (lo, hi) = match base {
                    PtrBase::Store => (
                        SVal {
                            term: self.read_var(*offset)?,
                            ty: ValTy::U32,
                            known: self.v_const.get(*offset).copied().flatten().map(u64::from),
                        },
                        SVal {
                            term: self.read_var(*offset + 1)?,
                            ty: ValTy::U32,
                            known: self
                                .v_const
                                .get(*offset + 1)
                                .copied()
                                .flatten()
                                .map(u64::from),
                        },
                    ),
                    PtrBase::Local(name) => (
                        self.read_local_elem(name, *offset)?,
                        self.read_local_elem(name, *offset + 1)?,
                    ),
                };
                let term = self.def(Sort::Bv(64), &app("concat", &[&hi.term, &lo.term]));
                let known = lo
                    .known
                    .zip(hi.known)
                    .map(|(l, h)| (h << 32) | (l & 0xffff_ffff));
                Ok(SVal {
                    term,
                    ty: ValTy::U64,
                    known,
                })
            }
            CExpr::Cast(cty, inner) => {
                let v = self.eval_expr(guard, inner)?;
                Ok(self.cast(v, ValTy::from_ctype(*cty)))
            }
            CExpr::Unary(op, inner) => {
                let v = self.eval_expr(guard, inner)?;
                match op {
                    CUnOp::Not => {
                        let (b, k) = self.to_bool(&v);
                        Ok(SVal {
                            term: not(&b),
                            ty: ValTy::Bool,
                            known: k.map(|x| u64::from(!x)),
                        })
                    }
                    CUnOp::BitNot => {
                        let ty = if v.ty == ValTy::Bool {
                            ValTy::I32
                        } else {
                            v.ty
                        };
                        let v = self.cast(v, ty);
                        let mask = if ty.width() == 64 {
                            u64::MAX
                        } else {
                            u64::from(u32::MAX)
                        };
                        Ok(SVal {
                            term: app("bvnot", &[&v.term]),
                            ty,
                            known: v.known.map(|x| (!x) & mask),
                        })
                    }
                    CUnOp::Neg => {
                        let ty = if v.ty == ValTy::Bool {
                            ValTy::I32
                        } else {
                            v.ty
                        };
                        let v = self.cast(v, ty);
                        let mask = if ty.width() == 64 {
                            u64::MAX
                        } else {
                            u64::from(u32::MAX)
                        };
                        let known = if ty.is_signed() {
                            self.check_signed_neg(guard, &v)
                        } else {
                            v.known.map(|x| 0u64.wrapping_sub(x) & mask)
                        };
                        Ok(SVal {
                            term: app("bvneg", &[&v.term]),
                            ty,
                            known,
                        })
                    }
                }
            }
            CExpr::Binary(op, lhs, rhs) => self.eval_bin(guard, *op, lhs, rhs),
            CExpr::Ternary(cond, t, f) => {
                let cv = self.eval_expr(guard, cond)?;
                let (cb, ck) = self.to_bool(&cv);
                let g_t = self.guard(and(&[guard.to_string(), cb.clone()]));
                let g_f = self.guard(and(&[guard.to_string(), not(&cb)]));
                let tv = self.eval_expr(&g_t, t)?;
                let fv = self.eval_expr(&g_f, f)?;
                let ty = common_ty(tv.ty, fv.ty);
                let (tv, fv) = (self.cast(tv, ty), self.cast(fv, ty));
                let term = if tv.term == fv.term {
                    tv.term
                } else {
                    self.def(ty.sort(), &ite(&cb, &tv.term, &fv.term))
                };
                let known = match ck {
                    Some(true) => tv.known,
                    Some(false) => fv.known,
                    None if tv.known == fv.known => tv.known,
                    None => None,
                };
                Ok(SVal { term, ty, known })
            }
            CExpr::Helper(name, args) => self.eval_helper(guard, name, args),
        }
    }

    fn eval_bin(
        &mut self,
        guard: &str,
        op: CBinOp,
        lhs: &CExpr,
        rhs: &CExpr,
    ) -> Result<SVal, CgenError> {
        if matches!(op, CBinOp::LogAnd | CBinOp::LogOr) {
            let lv = self.eval_expr(guard, lhs)?;
            let (lb, lk) = self.to_bool(&lv);
            let rg = match op {
                CBinOp::LogAnd => self.guard(and(&[guard.to_string(), lb.clone()])),
                CBinOp::LogOr => self.guard(and(&[guard.to_string(), not(&lb)])),
                _ => unreachable!(),
            };
            let rv = self.eval_expr(&rg, rhs)?;
            let (rb, rk) = self.to_bool(&rv);
            let (term, known) = match op {
                CBinOp::LogAnd => (
                    and(&[lb, rb]),
                    match (lk, rk) {
                        (Some(false), _) | (_, Some(false)) => Some(0),
                        (Some(true), Some(true)) => Some(1),
                        _ => None,
                    },
                ),
                CBinOp::LogOr => (
                    or(&[lb, rb]),
                    match (lk, rk) {
                        (Some(true), _) | (_, Some(true)) => Some(1),
                        (Some(false), Some(false)) => Some(0),
                        _ => None,
                    },
                ),
                _ => unreachable!(),
            };
            return Ok(SVal {
                term,
                ty: ValTy::Bool,
                known,
            });
        }
        let lv = self.eval_expr(guard, lhs)?;
        let rv = self.eval_expr(guard, rhs)?;
        if matches!(op, CBinOp::Shl | CBinOp::Shr) {
            return self.eval_shift(guard, op, lv, rv);
        }
        let ty = common_ty(lv.ty, rv.ty);
        let (a, b) = (self.cast(lv, ty), self.cast(rv, ty));
        let w = ty.width();
        let mask = if w == 64 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        let signed = ty.is_signed();
        match op {
            CBinOp::Add | CBinOp::Sub | CBinOp::Mul | CBinOp::Xor | CBinOp::And | CBinOp::Or => {
                let known = if signed && matches!(op, CBinOp::Add | CBinOp::Sub | CBinOp::Mul) {
                    self.check_signed_arith(guard, op, &a, &b)
                } else {
                    a.known.zip(b.known).map(|(x, y)| {
                        (match op {
                            CBinOp::Add => x.wrapping_add(y),
                            CBinOp::Sub => x.wrapping_sub(y),
                            CBinOp::Mul => x.wrapping_mul(y),
                            CBinOp::Xor => x ^ y,
                            CBinOp::And => x & y,
                            CBinOp::Or => x | y,
                            _ => unreachable!(),
                        }) & mask
                    })
                };
                let term = match op {
                    CBinOp::Add => app("bvadd", &[&a.term, &b.term]),
                    CBinOp::Sub => app("bvsub", &[&a.term, &b.term]),
                    CBinOp::Mul => mul(w, &a.term, &b.term),
                    CBinOp::Xor => app("bvxor", &[&a.term, &b.term]),
                    CBinOp::And => app("bvand", &[&a.term, &b.term]),
                    CBinOp::Or => app("bvor", &[&a.term, &b.term]),
                    _ => unreachable!(),
                };
                Ok(SVal { term, ty, known })
            }
            CBinOp::Eq | CBinOp::Ne | CBinOp::Lt | CBinOp::Le | CBinOp::Gt | CBinOp::Ge => {
                let term = match op {
                    CBinOp::Eq => eq(&a.term, &b.term),
                    CBinOp::Ne => not(&eq(&a.term, &b.term)),
                    CBinOp::Lt => app(if signed { "bvslt" } else { "bvult" }, &[&a.term, &b.term]),
                    CBinOp::Le => app(if signed { "bvsle" } else { "bvule" }, &[&a.term, &b.term]),
                    CBinOp::Gt => app(if signed { "bvsgt" } else { "bvugt" }, &[&a.term, &b.term]),
                    CBinOp::Ge => app(if signed { "bvsge" } else { "bvuge" }, &[&a.term, &b.term]),
                    _ => unreachable!(),
                };
                let known = a.known.zip(b.known).map(|(x, y)| {
                    let res = if signed && w == 32 {
                        cmp_ord(op, (x as u32 as i32).cmp(&(y as u32 as i32)))
                    } else if signed && w == 64 {
                        cmp_ord(op, (x as i64).cmp(&(y as i64)))
                    } else {
                        cmp_ord(op, (x & mask).cmp(&(y & mask)))
                    };
                    u64::from(res)
                });
                Ok(SVal {
                    term,
                    ty: ValTy::Bool,
                    known,
                })
            }
            CBinOp::Shl | CBinOp::Shr | CBinOp::LogAnd | CBinOp::LogOr => unreachable!(),
        }
    }
}

fn cmp_ord(op: CBinOp, ord: std::cmp::Ordering) -> bool {
    use std::cmp::Ordering::*;
    match op {
        CBinOp::Eq => ord == Equal,
        CBinOp::Ne => ord != Equal,
        CBinOp::Lt => ord == Less,
        CBinOp::Le => ord != Greater,
        CBinOp::Gt => ord == Greater,
        CBinOp::Ge => ord != Less,
        _ => unreachable!(),
    }
}
