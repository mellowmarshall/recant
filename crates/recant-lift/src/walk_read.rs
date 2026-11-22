//! Operand reads of [`Walk`] (`crate::walk`): the expression of an
//! operand, of a returned word, and of an instruction.

use crate::error::Error;
use crate::llvm::{Inst, Operand};
use crate::ops::{self, Arg};
use crate::walk::{Bind, MAX_EXPR, RetVal, Walk};
use recant_syntax::ast::Expr;

impl Walk<'_> {
    /// The expression that reads operand `o`, in loop context `ctx`.
    pub(crate) fn read(
        &self,
        o: &Operand,
        ctx: Option<&crate::inplace::LoopCtx>,
    ) -> Result<Arg, Error> {
        let n = match o {
            Operand::Const(k) => {
                return Ok(Arg {
                    e: ops::lit(*k),
                    k: Some(*k),
                });
            }
            Operand::Undef => {
                return Ok(Arg {
                    e: ops::lit(0),
                    k: Some(0),
                });
            }
            Operand::Local(n) => n,
        };
        if let Some(c) = ctx.filter(|c| c.loc.contains_key(n)) {
            return self.read_loop(n, c);
        }
        match self.env.get(n) {
            Some(Bind::Var(v)) => Ok(Arg {
                e: ops::var(v),
                k: None,
            }),
            Some(Bind::Loop(i)) => self.read_loop(n, &self.loops[*i]),
            Some(Bind::Pure(e)) => Ok(Arg {
                e: e.clone(),
                k: None,
            }),
            Some(Bind::Load { .. }) => Err(Error::Internal(format!(
                "forwarded load `%{n}` read outside return"
            ))),
            None => Err(Error::Internal(format!(
                "`%{n}` is read before it is defined"
            ))),
        }
    }

    /// Read return operand `o`: either a forwarded read-only load or an
    /// expression.
    pub(crate) fn read_ret(&self, o: &Operand) -> Result<RetVal, Error> {
        if let Operand::Local(n) = o
            && let Some(Bind::Load { base, len, idx }) = self.env.get(n)
        {
            return Ok(RetVal::Load {
                base: *base,
                len: *len,
                idx: idx.clone(),
            });
        }
        Ok(RetVal::Expr(self.read(o, None)?.e))
    }

    /// The expression that computes `inst` from its operands. A division
    /// has none: outside loops [`Walk::region`] steps it
    /// (`crate::divide`); in a loop it is no in-place step. A shift by a
    /// value has one (the sum over every amount), which a loop lifted in
    /// place takes; outside loops [`Walk::region`] steps it instead
    /// (`crate::rules::shift_steps`).
    pub(crate) fn expr(
        &self,
        inst: &Inst,
        ctx: Option<&crate::inplace::LoopCtx>,
    ) -> Result<Expr, Error> {
        let args = inst
            .op
            .operands()
            .into_iter()
            .map(|o| self.read(o, ctx))
            .collect::<Result<Vec<_>, _>>()?;
        let e = match (ops::of(inst, &args), ctx) {
            (Some(e), _) => e,
            (None, Some(c)) => {
                return Err(self.not_in_place(
                    c.block,
                    inst.line,
                    format!("the division or load `%{}` is no in-place step", inst.name),
                ));
            }
            (None, None) => {
                return Err(Error::Internal(format!(
                    "the division `%{}` read as an expression",
                    inst.name
                )));
            }
        };
        if ops::size(&e) > MAX_EXPR {
            return Err(Error::Unsupported {
                func: self.f.name.clone(),
                line: inst.line,
                construct: format!("expression of more than {MAX_EXPR} nodes"),
            });
        }
        Ok(e)
    }
}
