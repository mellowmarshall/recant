use crate::cgen_cert::CgenError;
use crate::cgen_eval::CEval;
use crate::cgen_eval_ops::{SVal, ValTy};
use crate::cgen_expr::CBinOp;
use crate::cgen_lex::IntLit;
use crate::smtlib::{app, eq, extract, lit, not, sext};

pub(crate) fn eval_lit(n: IntLit) -> Result<SVal, CgenError> {
    let ty = match n.long {
        1 => {
            return Err(CgenError::Unsupported(
                "platform-dependent C long literal suffix is outside the modeled fragment".into(),
            ));
        }
        2 => {
            if n.unsigned {
                ValTy::U64
            } else if n.val <= i64::MAX as u64 {
                ValTy::I64
            } else if n.hex_or_oct {
                ValTy::U64
            } else {
                return Err(CgenError::Unsupported(
                    "decimal LL literal exceeds int64_t".into(),
                ));
            }
        }
        0 => {
            if n.unsigned {
                if n.val <= u64::from(u32::MAX) {
                    ValTy::U32
                } else {
                    ValTy::U64
                }
            } else if n.hex_or_oct {
                if n.val <= i32::MAX as u64 {
                    ValTy::I32
                } else if n.val <= u64::from(u32::MAX) {
                    ValTy::U32
                } else if n.val <= i64::MAX as u64 {
                    ValTy::I64
                } else {
                    ValTy::U64
                }
            } else if n.val <= i32::MAX as u64 {
                ValTy::I32
            } else if n.val <= i64::MAX as u64 {
                ValTy::I64
            } else {
                return Err(CgenError::Unsupported(
                    "unsuffixed decimal literal exceeds int64_t".into(),
                ));
            }
        }
        _ => {
            return Err(CgenError::Unsupported(
                "unsupported C integer literal suffix".into(),
            ));
        }
    };
    Ok(SVal {
        term: lit(ty.width(), n.val),
        ty,
        known: Some(n.val),
    })
}

impl CEval<'_> {
    pub(crate) fn eval_shift(
        &mut self,
        guard: &str,
        op: CBinOp,
        lv: SVal,
        rv: SVal,
    ) -> Result<SVal, CgenError> {
        let ty = if lv.ty == ValTy::Bool {
            ValTy::I32
        } else {
            lv.ty
        };
        if ty.is_signed() {
            return Err(CgenError::Unsupported(
                "raw signed C shift is outside the modeled fragment".into(),
            ));
        }
        let w = ty.width();
        let rw = rv.ty.width();
        let rhs_known_ok = rv.known.map(|k| match rw {
            1 => k <= 1,
            32 => (k & 0xffff_ffff) < u64::from(w),
            64 => k < u64::from(w),
            _ => false,
        });
        if rhs_known_ok != Some(true) {
            let in_bounds = if rv.ty == ValTy::Bool {
                "true".to_string()
            } else {
                app("bvult", &[&rv.term, &lit(rw, u64::from(w))])
            };
            self.require_no_ub(guard, in_bounds);
        }
        let a = self.cast(lv, ty);
        let b = self.cast(rv, ty);
        let term = match op {
            CBinOp::Shl => app("bvshl", &[&a.term, &b.term]),
            CBinOp::Shr => app("bvlshr", &[&a.term, &b.term]),
            _ => unreachable!(),
        };
        let mask = if w == 64 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        let known = if rhs_known_ok == Some(true) {
            a.known.zip(b.known).map(|(x, k)| match op {
                CBinOp::Shl => x.wrapping_shl(k as u32) & mask,
                CBinOp::Shr => (x & mask).wrapping_shr(k as u32),
                _ => unreachable!(),
            })
        } else {
            None
        };
        Ok(SVal { term, ty, known })
    }

    pub(crate) fn check_signed_neg(&mut self, guard: &str, v: &SVal) -> Option<u64> {
        let w = v.ty.width();
        let mask = if w == 64 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        if let Some(k) = v.known {
            let ok = if w == 32 {
                (k as u32 as i32).checked_neg().is_some()
            } else {
                (k as i64).checked_neg().is_some()
            };
            if ok {
                return Some(0u64.wrapping_sub(k) & mask);
            }
            self.require_no_ub(guard, "false".to_string());
            return None;
        }
        let min_val = lit(w, 1u64 << (w - 1));
        self.require_no_ub(guard, not(&eq(&v.term, &min_val)));
        None
    }

    pub(crate) fn check_signed_arith(
        &mut self,
        guard: &str,
        op: CBinOp,
        a: &SVal,
        b: &SVal,
    ) -> Option<u64> {
        let w = a.ty.width();
        if let (Some(x), Some(y)) = (a.known, b.known) {
            let checked = if w == 32 {
                let (sx, sy) = (x as u32 as i32, y as u32 as i32);
                match op {
                    CBinOp::Add => sx.checked_add(sy),
                    CBinOp::Sub => sx.checked_sub(sy),
                    CBinOp::Mul => sx.checked_mul(sy),
                    _ => unreachable!(),
                }
                .map(|r| u64::from(r as u32))
            } else {
                let (sx, sy) = (x as i64, y as i64);
                match op {
                    CBinOp::Add => sx.checked_add(sy),
                    CBinOp::Sub => sx.checked_sub(sy),
                    CBinOp::Mul => sx.checked_mul(sy),
                    _ => unreachable!(),
                }
                .map(|r| r as u64)
            };
            if let Some(res) = checked {
                return Some(res);
            }
            self.require_no_ub(guard, "false".to_string());
            return None;
        }
        let no_ovf = match op {
            CBinOp::Add => {
                let sum = app("bvadd", &[&sext(1, &a.term), &sext(1, &b.term)]);
                eq(&extract(w, w, &sum), &extract(w - 1, w - 1, &sum))
            }
            CBinOp::Sub => {
                let diff = app("bvsub", &[&sext(1, &a.term), &sext(1, &b.term)]);
                eq(&extract(w, w, &diff), &extract(w - 1, w - 1, &diff))
            }
            CBinOp::Mul => {
                let prod = app("bvmul", &[&sext(w, &a.term), &sext(w, &b.term)]);
                eq(&prod, &sext(w, &extract(w - 1, 0, &prod)))
            }
            _ => unreachable!(),
        };
        self.require_no_ub(guard, no_ovf);
        None
    }
}
