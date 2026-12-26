//! The per-instruction steps of [`Walk::region`] (`crate::walk`) outside
//! loops: read-modify-write fusions, stores at a run-time index, folded
//! pure values, in-place updates, and fresh Bennett ancillas. A store loop's
//! pass leaves its stores to the loop's end (`crate::store_loop`).

use crate::error::Error;
use crate::llvm::{Bin, Intrinsic, Op, Operand};
use crate::ops;
use crate::walk::{Bind, Role, Walk, update};
use recant_ast::ast::{Stmt, UpdateOp};

impl Walk<'_> {
    /// The steps of the instructions of block `cur` (outside loops), in
    /// order, appended to `out`.
    pub(crate) fn insts(&mut self, cur: usize, out: &mut Vec<Stmt>) -> Result<(), Error> {
        let blk = &self.f.blocks[cur];
        let mut taken = 0;
        for (i, inst) in blk.insts.iter().enumerate() {
            if taken > 0 {
                // the add and the store of a read-modify-write
                taken -= 1;
                continue;
            }
            self.rules
                .insert(inst.name.clone(), crate::rules::name(&inst.op));
            if self.held.contains(&inst.name) {
                continue;
            }
            if let Op::Call(callee, args) = &inst.op {
                // a pure scalar call's site (`crate::scall`, #1026)
                let n = out.len();
                out.extend(self.call_site(&inst.name, (callee, args))?);
                self.at.place_all(&mut out[n..], inst.line);
                continue;
            }
            if let Some(cc) = crate::rmw::ctpop_cmp(self.f, cur, i) {
                for m in [cc.pop, &cc.cmp.name] {
                    self.rules.insert(m.to_string(), cc.rule);
                }
                let v = self.var_for(&cc.cmp.name, Role::Value);
                let e = ops::ctpop_cmp(cc.eq1, &self.read(cc.x, None)?);
                out.push(self.at.place(update(UpdateOp::Xor, &v, e), cc.cmp.line));
                self.path.wrote(&v, &cc.cmp.name);
                self.env.insert(cc.cmp.name.clone(), Bind::Var(v));
                taken = 1;
                continue;
            }
            if let Some(r) = crate::rmw::triple(self.f, cur, i) {
                if !self.checked_stores
                    && self.iterations.contains_key(&blk.label)
                    && !matches!(blk.insts[i + 2].op, Op::Store(a, ..)
                        if self.f.memory.as_ref().is_some_and(|m| m.arrays[a].slice))
                {
                    return Err(crate::store::in_loop(&self.f.name, inst.line));
                }
                let n = out.len();
                out.extend(self.rmw(&r)?);
                self.at.place_all(&mut out[n..], inst.line);
                taken = 2;
                continue;
            }
            if let Op::Store(a, k, x, v) = &inst.op {
                if !self.checked_stores
                    && self.iterations.contains_key(&blk.label)
                    && !self.f.memory.as_ref().is_some_and(|m| m.arrays[*a].slice)
                {
                    return Err(crate::store::in_loop(&self.f.name, inst.line));
                }
                let n = out.len();
                out.extend(self.store((*a, *k), (x, v), &inst.name)?);
                self.at.place_all(&mut out[n..], inst.line);
                continue;
            }
            let mut cached_expr = None;
            if let Some(e) = self.fold_dead_or_atom(cur, i, &mut cached_expr)? {
                self.pin_pure_uses(cur, i, &inst.name, &e);
                self.env.insert(inst.name.clone(), Bind::Pure(e));
                continue;
            }
            if let Some((x, op, e)) = self.straight(cur, i, false)? {
                out.push(self.at.place(update(op, &x, e), inst.line));
                self.var_of.insert(inst.name.clone(), x.clone());
                self.path.wrote(&x, &inst.name);
                self.env.insert(inst.name.clone(), Bind::Var(x));
                continue;
            }
            if let Some(e) = self.fold_pure(cur, i, &mut cached_expr)? {
                self.pin_pure_uses(cur, i, &inst.name, &e);
                self.env.insert(inst.name.clone(), Bind::Pure(e));
                continue;
            }
            if let Some((x, op, e)) = self.straight(cur, i, true)? {
                out.push(self.at.place(update(op, &x, e), inst.line));
                self.var_of.insert(inst.name.clone(), x.clone());
                self.path.wrote(&x, &inst.name);
                self.env.insert(inst.name.clone(), Bind::Var(x));
                continue;
            }
            if let Some((base, len, idx)) = self.fold_return_load(cur, i)? {
                self.pin_pure_uses(cur, i, &inst.name, &idx);
                self.env
                    .insert(inst.name.clone(), Bind::Load { base, len, idx });
                continue;
            }
            let v = self.var_for(&inst.name, Role::Value);
            let n = out.len();
            match &inst.op {
                Op::Div(d, a, b) => out.extend(self.divide(*d, inst.width, (a, b), &v)?),
                Op::Bin(op @ (Bin::Shl | Bin::Lshr | Bin::Ashr), a, n @ Operand::Local(_)) => {
                    out.extend(self.shift((*op, inst.width, &inst.name), (a, n), &v)?)
                }
                Op::Intrinsic(f @ (Intrinsic::Fshl | Intrinsic::Fshr), args)
                    if matches!(args.get(2), Some(Operand::Local(_))) =>
                {
                    out.extend(self.funnel(
                        (*f, inst.width, &inst.name),
                        (&args[0], &args[1], &args[2]),
                        &v,
                    )?)
                }
                Op::Intrinsic(Intrinsic::Ctlz, args)
                    if matches!(args.first(), Some(Operand::Local(_))) =>
                {
                    out.extend(self.ctlz(&inst.name, &args[0], &v)?)
                }
                Op::Load(a, k, x) => {
                    let m = self.f.memory.as_ref().ok_or_else(|| {
                        Error::Internal(format!("the load `%{}` of no array", inst.name))
                    })?;
                    let len = m.load_mask_len(*a, *k, matches!(x, Operand::Const(_)));
                    out.push(crate::rules::load(
                        &v,
                        (m.reached(*a) + k, len),
                        self.read(x, None)?.e,
                    ));
                }
                _ => {
                    let e = match cached_expr {
                        Some(e) => e,
                        None => self.expr(inst, None)?,
                    };
                    let op = crate::pure::fresh_update_op(&e);
                    out.push(update(op, &v, e));
                }
            }
            self.at.place_all(&mut out[n..], inst.line);
            self.path.wrote(&v, &inst.name);
            self.env.insert(inst.name.clone(), Bind::Var(v));
        }
        Ok(())
    }

    /// The statements of a store at a run-time index of value `v` into
    /// word `k + x` of array `a`'s shadow (`crate::store`): a fresh history
    /// word.
    fn store(
        &mut self,
        (a, k): (usize, u32),
        (x, v): (&Operand, &Operand),
        name: &str,
    ) -> Result<Vec<Stmt>, Error> {
        let m = self
            .f
            .memory
            .as_ref()
            .ok_or_else(|| Error::Internal(format!("the store `{name}` of no array")))?;
        let len = m.arrays[a].len() - k;
        let at = crate::store::bounded_address(m.reached(a) + k, len, self.read(x, None)?.e);
        let h = self.var_for(name, Role::History);
        // `h` then holds the overwritten word, no LLVM value
        self.path.lost(&h);
        Ok(crate::store::exchanges(&h, at, self.read(v, None)?.e))
    }
}
