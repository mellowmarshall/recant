//! Multi-step lowering helpers of [`Walk`] (`crate::walk`): unrolled-loop
//! marks, division chains, variable-amount shifts, funnel shifts, and `ctlz`
//! binary search stages.

use crate::error::Error;
use crate::llvm::{Bin, Div, Intrinsic, Operand};
use crate::walk::{Role, Walk, update};
use recant_syntax::ast::{Stmt, UpdateOp};

impl Walk<'_> {
    /// The mark of iteration `j` of the unrolled loop at `head`
    /// ([`crate::rules::mark`]), with a counter of its own. It is a loop
    /// top where the lifter states the relation; `inv(C)` counts it back
    /// to 0.
    pub(crate) fn mark(&mut self, head: String, j: usize) -> Stmt {
        let k = self.aux_for(&format!("k.{head}~{j}.{}", self.tops.len()), Role::Counter);
        self.tops.push(crate::relation::Top {
            block: head,
            iteration: Some(j),
            counter: k.clone(),
            left: None,
            path: self.path.clone(),
        });
        self.path.lost(&k);
        crate::rules::mark(&k)
    }

    /// The steps of the division `d` of `a` by `b` at width `w` into the
    /// ancilla `v`: the division's steps on the scratch ancillas (fewer
    /// under a dividend bound), the copy of its result into `v`, and the
    /// steps undone (`crate::divide`).
    pub(crate) fn divide(
        &mut self,
        d: Div,
        w: u32,
        (a, b): (&Operand, &Operand),
        v: &str,
    ) -> Result<Vec<Stmt>, Error> {
        // the dividend's bound, in definition order (`crate::divide_bound`)
        let amax = crate::divide_bound::operand(&self.div_bounds, a, w);
        let (a, b) = (self.read(a, None)?, self.read(b, None)?);
        let scratch = |i: usize| self.aux_for(&format!("div.{i}"), Role::Scratch);
        let (mut steps, result) = crate::divide::divide_under(d, (w, amax), &a, &b, scratch);
        let undo = crate::embed::invert(&steps).map_err(Error::Internal)?;
        steps.push(update(UpdateOp::Xor, v, result));
        steps.extend(undo);
        Ok(steps)
    }

    /// The steps of the funnel shift `f` of `a` and `b` by the value `n`
    /// at width `w` into `v`, with an ancilla of its own for `2^(n & (w - 1))`
    /// (`m`, `crate::rules::funnel_steps`, #608).
    pub(crate) fn funnel(
        &mut self,
        (f, w, name): (Intrinsic, u32, &str),
        (a, b, n): (&Operand, &Operand, &Operand),
        v: &str,
    ) -> Result<Vec<Stmt>, Error> {
        if w >= 32 && a == b {
            let (a, n) = (self.read(a, None)?, self.read(n, None)?);
            return Ok(crate::rules::funnel_rotate_steps(f, &a, &n, v));
        }
        let (a, b, n) = (
            self.read(a, None)?,
            self.read(b, None)?,
            self.read(n, None)?,
        );
        let m = self.aux_for(&format!("shift.{name}"), Role::Power);
        self.path.lost(&m);
        Ok(crate::rules::funnel_steps(f, w, &a, &b, &n, &m, v))
    }

    /// The steps of `llvm.ctlz.i32(a, false)` into `v`, with four stage
    /// ancillas (`crate::rules::ctlz_steps`, #640).
    pub(crate) fn ctlz(&mut self, name: &str, a: &Operand, v: &str) -> Result<Vec<Stmt>, Error> {
        let a = self.read(a, None)?;
        let y = [
            self.aux_for(&format!("ctlz.{name}.0"), Role::Ctlz),
            self.aux_for(&format!("ctlz.{name}.1"), Role::Ctlz),
            self.aux_for(&format!("ctlz.{name}.2"), Role::Ctlz),
            self.aux_for(&format!("ctlz.{name}.3"), Role::Ctlz),
        ];
        for s in &y {
            self.path.lost(s);
        }
        Ok(crate::rules::ctlz_steps(
            &a,
            [&y[0], &y[1], &y[2], &y[3]],
            v,
        ))
    }

    /// The steps of the shift `op` of `a` by the value `n` at width `w` into
    /// the ancilla `v`, with an ancilla of its own for `2^n` (`m`,
    /// `crate::rules::shift_steps`, #367).
    pub(crate) fn shift(
        &mut self,
        (op, w, name): (Bin, u32, &str),
        (a, n): (&Operand, &Operand),
        v: &str,
    ) -> Result<Vec<Stmt>, Error> {
        let (a, n) = (self.read(a, None)?, self.read(n, None)?);
        let m = self.aux_for(&format!("shift.{name}"), Role::Power);
        // `m` holds `2^n`, no LLVM value, at every loop top after here
        self.path.lost(&m);
        Ok(crate::rules::shift_steps(op, w, &a, &n, &m, v))
    }
}
