//! Pure-expression folding, liveness, pinning, and fresh-target update
//! selection for [`Walk`] (#648, #672).
//!
//! Dead pure instructions, zero-cost atoms (`Lit` or non-mutable `Var`), and
//! small single-live-use pure instructions (feeding a later instruction or
//! `Term::Ret` in the same block) bind directly to `Bind::Pure(e)` with no
//! ancilla and no compute/uncompute statement pair. Variables read by any
//! folded expression are pinned (`pure_pin` / `pinned_vars`) across all
//! syntactic uses (`cfg.uses`, including dead consumers checked by
//! `recant-smt::lift_struct_match`) so `straight` never updates them in place
//! before a consumer reads them.

use crate::cfg::Cfg;
use crate::error::Error;
use crate::llvm::{Bin, Function, Intrinsic, Op, Operand, Term};
use crate::ops;
use crate::walk::Walk;
use recant_ast::ast::{Expr, ExprKind, UpdateOp};
use std::collections::{HashMap, HashSet};

/// The largest folded straight-line single-use pure expression (AST nodes and
/// depth) kept without an ancilla (#648): large enough to fold narrow masks,
/// compares, shifts, and `two64` intermediates into their single consumer
/// while keeping backend selection within temporary registers (zero temp-slot
/// spilling) and Z3 queries small.
const MAX_PURE_NODES: usize = 8;
const MAX_PURE_DEPTH: usize = 4;

/// The node cap for a tree of only `^`, `&`, `|`, and shifts under spill
/// pressure (#779): one more node folds the 64 9-node `Maj` trees,
/// `((a ^ b) & c) ^ (a & b)`, of `sha256::compress` into their consumer.
/// Other trees keep [`MAX_PURE_NODES`].
const MAX_BITWISE_PURE_NODES: usize = 9;

/// The variable count (inputs + ancillas) at which the 9-node bitwise cap
/// applies: `Layout::registers` needs `vars < LAST_FREE`, so at `>= LAST_FREE`
/// the scalar module surely spills and an ancilla costs memory traffic that a
/// recomputed node does not. `recant-backend` is a dev-dependency of this
/// crate, so a unit test pins this value to `recant_backend::regs::LAST_FREE`.
const BITWISE_SPILL_VARS: usize = 29;

/// Live instruction positions and live-only uses computed by [`compute_liveness`].
pub(crate) struct Liveness {
    pub(crate) insts: HashSet<(usize, usize)>,
    pub(crate) uses: HashMap<String, Vec<crate::cfg::Use>>,
}

/// Whether `e` always evaluates to `0` or `1` (matching `recant-backend`'s
/// `select::is_bool` so `x ^= c * y` keeps its `NEG + ANDX` lowering instead
/// of falling back to `MAC` via `x += c * y`).
fn is_bool_expr(e: &Expr) -> bool {
    use recant_ast::ast::BinOp;
    use recant_ast::ast::ShiftOp;
    match &e.kind {
        ExprKind::Lit(0 | 1) | ExprKind::Not(_) | ExprKind::Bin(BinOp::Eq | BinOp::Lt, ..) => true,
        ExprKind::Shift(ShiftOp::Right, _, k) => *k >= 31,
        ExprKind::Bin(BinOp::And, a, b) => is_bool_expr(a) || is_bool_expr(b),
        ExprKind::Bin(BinOp::Or | BinOp::Xor | BinOp::Mul, a, b) => {
            is_bool_expr(a) && is_bool_expr(b)
        }
        _ => false,
    }
}

/// Update operator for writing `e` into a fresh zero variable (`x op= e`):
/// `+=` for sums, differences, and non-boolean products (matching
/// `recant-backend`'s `add_into` without a temporary copy), `^=` otherwise
/// (preserving `xor_into`'s boolean-mask `ANDX` and `CSWAP` lowerings).
pub(crate) fn fresh_update_op(e: &Expr) -> UpdateOp {
    use recant_ast::ast::BinOp;
    match &e.kind {
        ExprKind::Bin(BinOp::Add | BinOp::Sub, ..) => UpdateOp::Add,
        ExprKind::Bin(BinOp::Mul, a, b) if !is_bool_expr(a) && !is_bool_expr(b) => UpdateOp::Add,
        _ => UpdateOp::Xor,
    }
}

/// Effective node count of `e` for `fold_pure` (`!!x` wrappers unwrap at zero
/// cost in `recant-backend::select`, so `select` keeps its pre-`!!` size).
fn pure_size(e: &Expr) -> usize {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) => 1,
        ExprKind::Not(a) => match &a.kind {
            ExprKind::Not(x) => pure_size(x),
            _ => 1 + pure_size(a),
        },
        ExprKind::Shift(_, a, _) => 1 + pure_size(a),
        ExprKind::Bin(_, a, b) => 1 + pure_size(a) + pure_size(b),
        ExprKind::Wide(_, args) => 1 + args.iter().map(pure_size).sum::<usize>(),
    }
}

/// Whether `e` uses only literals, variables, shifts, `^`, `&`, and `|`
/// (boolean `!` is not bitwise: it selects to a compare).
fn is_bitwise_pure(e: &Expr) -> bool {
    use recant_ast::ast::BinOp;
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) => true,
        ExprKind::Shift(_, a, _) => is_bitwise_pure(a),
        ExprKind::Bin(BinOp::Xor | BinOp::And | BinOp::Or, a, b) => {
            is_bitwise_pure(a) && is_bitwise_pure(b)
        }
        _ => false,
    }
}

/// Nesting depth of `e` (leaves have depth 0; `!!x` wrappers unwrap at zero cost).
fn expr_depth(e: &Expr) -> usize {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(_) => 0,
        ExprKind::Bin(_, a, b) => 1 + expr_depth(a).max(expr_depth(b)),
        ExprKind::Not(a) => match &a.kind {
            ExprKind::Not(x) => expr_depth(x),
            _ => 1 + expr_depth(a),
        },
        ExprKind::Shift(_, a, _) => 1 + expr_depth(a),
        ExprKind::Wide(_, args) => 1 + args.iter().map(expr_depth).max().unwrap_or(0),
    }
}

/// Collect every variable name read by `e`.
fn collect_vars(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(n) => {
            if !out.contains(&n.text) {
                out.push(n.text.clone());
            }
        }
        ExprKind::Bin(_, a, b) => {
            collect_vars(a, out);
            collect_vars(b, out);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => collect_vars(a, out),
        ExprKind::Wide(_, args) => args.iter().for_each(|a| collect_vars(a, out)),
    }
}

/// Whether folding a pure expression of AST size `sz` for `%name` into
/// `consumer` avoids duplicating non-trivial subexpressions: single-node
/// identities (`zext`/`freeze`/literals) always fold; larger expressions fold
/// only when `%name` appears once in `consumer` and in a single-read template
/// slot.
fn consumer_accepts_pure(consumer: &Op, name: &str, sz: usize) -> bool {
    let is_name = |o: &Operand| matches!(o, Operand::Local(n) if n == name);
    let count = consumer
        .operands()
        .into_iter()
        .filter(|o| is_name(o))
        .count();
    if count != 1 {
        return sz <= 1;
    }
    if sz <= 1 {
        return true;
    }
    match consumer {
        Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Xor | Bin::And | Bin::Or, _, _) => true,
        Op::Bin(Bin::Shl | Bin::Lshr, a, Operand::Const(_)) => is_name(a),
        Op::Icmp(
            crate::llvm::Pred::Eq
            | crate::llvm::Pred::Ne
            | crate::llvm::Pred::Ult
            | crate::llvm::Pred::Ugt
            | crate::llvm::Pred::Ule
            | crate::llvm::Pred::Uge,
            _,
            _,
        ) => true,
        Op::Select(c, a, _) => is_name(c) || is_name(a),
        Op::Zext(_) | Op::Sext(_) | Op::Trunc(_) | Op::Freeze(_) => true,
        Op::Store(_, _, _, v) => is_name(v),
        _ => false,
    }
}

/// Whether `op` is a pure `Template::Expr` instruction eligible for
/// `Bind::Pure` folding (matching `recant-smt::lift_struct_match`).
pub(crate) fn is_pure_foldable(op: &Op) -> bool {
    match op {
        Op::Div(..) | Op::Load(..) | Op::Store(..) | Op::Call(..) => false,
        Op::Bin(Bin::Shl | Bin::Lshr | Bin::Ashr, _, Operand::Local(_)) => false,
        Op::Intrinsic(Intrinsic::Fshl | Intrinsic::Fshr, args)
            if matches!(args.get(2), Some(Operand::Local(_))) =>
        {
            false
        }
        Op::Intrinsic(Intrinsic::Ctlz, args) if matches!(args.first(), Some(Operand::Local(_))) => {
            false
        }
        _ => true,
    }
}

/// Compute live `(block, inst_idx)` instructions and live-only uses via
/// backward reachability from returns, branch conditions, phis, self-loops,
/// `ctpop_cmp` pairs, `rmw` triples, and non-pure-foldable instructions.
pub(crate) fn compute_liveness(f: &Function, cfg: &Cfg, guarded: bool) -> Liveness {
    let mut def_of: HashMap<&str, (usize, usize)> = HashMap::new();
    for (b, blk) in f.blocks.iter().enumerate() {
        for (i, inst) in blk.insts.iter().enumerate() {
            def_of.insert(&inst.name, (b, i));
        }
    }
    let mut live: HashSet<(usize, usize)> = HashSet::new();
    let mut work: Vec<(usize, usize)> = Vec::new();
    let mark_loc =
        |b: usize, i: usize, live: &mut HashSet<(usize, usize)>, work: &mut Vec<(usize, usize)>| {
            if live.insert((b, i)) {
                work.push((b, i));
            }
        };
    let mark_op = |o: &Operand,
                   def_of: &HashMap<&str, (usize, usize)>,
                   live: &mut HashSet<(usize, usize)>,
                   work: &mut Vec<(usize, usize)>| {
        if let Operand::Local(n) = o
            && let Some(&(b, i)) = def_of.get(n.as_str())
            && live.insert((b, i))
        {
            work.push((b, i));
        }
    };
    for (b, blk) in f.blocks.iter().enumerate() {
        for p in &blk.phis {
            for (o, _) in &p.incoming {
                mark_op(o, &def_of, &mut live, &mut work);
            }
        }
        match &blk.term {
            Term::CondBr(c, _, _) => mark_op(c, &def_of, &mut live, &mut work),
            Term::Ret(vs) => {
                for v in vs {
                    mark_op(v, &def_of, &mut live, &mut work);
                }
            }
            Term::Br(_) | Term::Stop => {}
        }
        for (i, inst) in blk.insts.iter().enumerate() {
            if cfg.self_loop[b] || !is_pure_foldable(&inst.op) {
                mark_loc(b, i, &mut live, &mut work);
            } else if crate::rmw::ctpop_cmp(f, b, i).is_some() {
                mark_loc(b, i, &mut live, &mut work);
                if i + 1 < blk.insts.len() {
                    mark_loc(b, i + 1, &mut live, &mut work);
                }
            } else if crate::rmw::triple(f, b, i).is_some() {
                for j in i..(i + 3).min(blk.insts.len()) {
                    mark_loc(b, j, &mut live, &mut work);
                }
            }
        }
    }
    if guarded {
        for p in &f.panics {
            mark_op(&p.cond, &def_of, &mut live, &mut work);
        }
    }
    while let Some((b, i)) = work.pop() {
        for o in f.blocks[b].insts[i].op.operands() {
            mark_op(o, &def_of, &mut live, &mut work);
        }
    }

    let mut live_uses: HashMap<String, Vec<crate::cfg::Use>> = HashMap::new();
    let mut add = |o: &Operand, u: crate::cfg::Use| {
        if let Operand::Local(n) = o {
            live_uses.entry(n.clone()).or_default().push(u);
        }
    };
    for (b, blk) in f.blocks.iter().enumerate() {
        for p in &blk.phis {
            for (o, _) in &p.incoming {
                add(o, crate::cfg::Use::Other(b));
            }
        }
        for (i, inst) in blk.insts.iter().enumerate() {
            if live.contains(&(b, i)) {
                for o in inst.op.operands() {
                    add(o, crate::cfg::Use::Inst(b, i));
                }
            }
        }
        match &blk.term {
            Term::CondBr(c, _, _) => add(c, crate::cfg::Use::Other(b)),
            Term::Ret(vs) => {
                for v in vs {
                    add(v, crate::cfg::Use::Other(b));
                }
            }
            Term::Br(_) | Term::Stop => {}
        }
    }
    if guarded {
        for p in &f.panics {
            add(&p.cond, crate::cfg::Use::Other(cfg.index[&p.block]));
        }
    }
    Liveness {
        insts: live,
        uses: live_uses,
    }
}

impl Walk<'_> {
    /// Pin every variable read by a folded `Bind::Pure(e)` expression against
    /// in-place mutation (`straight`) across all syntactic uses of `name`
    /// (`cfg.uses`, including dead consumers checked by `lift_struct_match`).
    pub(crate) fn pin_pure_uses(&mut self, b: usize, i: usize, name: &str, e: &Expr) {
        let mut vars = Vec::new();
        collect_vars(e, &mut vars);
        if vars.is_empty() {
            return;
        }
        let Some(uses) = self.cfg.uses.get(name) else {
            return;
        };
        if uses.is_empty() {
            return;
        }
        let all_later_insts_in_b = uses
            .iter()
            .all(|u| matches!(u, crate::cfg::Use::Inst(ub, ui) if *ub == b && *ui > i));
        if all_later_insts_in_b {
            let until = uses
                .iter()
                .filter_map(|u| match u {
                    crate::cfg::Use::Inst(_, ui) => Some(*ui),
                    _ => None,
                })
                .max()
                .unwrap_or(i);
            for v in vars {
                self.pure_pin
                    .entry(v)
                    .and_modify(|u| *u = (*u).max(until))
                    .or_insert(until);
            }
            return;
        }
        let all_in_b = uses.iter().all(|u| match *u {
            crate::cfg::Use::Inst(ub, ui) => ub == b && ui > i,
            crate::cfg::Use::Other(ub) => ub == b && matches!(self.f.blocks[b].term, Term::Ret(_)),
        });
        if all_in_b {
            for v in vars {
                self.pure_pin.insert(v, usize::MAX);
            }
        } else {
            for v in vars {
                self.pinned_vars.insert(v);
            }
        }
    }

    /// Whether folding `%name` (defined at `(b, i)`) avoids hiding an LLVM
    /// value that `sim_lift` needs in a loop-top `Header` (`Holds::Value` or
    /// `facts`): when the function has no loop tops (neither in-place loops nor
    /// unrolled iteration marks), `sim_lift` runs as one segment so cross-block
    /// folding is safe; otherwise every syntactic use (`cfg.uses`) must stay
    /// inside block `b` (later instructions or `Term::Ret`, never a branch
    /// condition, phi, or another block).
    fn can_fold_uses(&self, b: usize, i: usize, name: &str) -> bool {
        let has_cuts = self.cfg.self_loop.iter().any(|&s| s) || !self.iterations.is_empty();
        if !has_cuts {
            return true;
        }
        let Some(uses) = self.cfg.uses.get(name) else {
            return true;
        };
        let blk = &self.f.blocks[b];
        uses.iter().all(|u| match *u {
            crate::cfg::Use::Inst(ub, ui) => ub == b && ui > i,
            crate::cfg::Use::Other(ub) => ub == b && matches!(blk.term, Term::Ret(_)),
        })
    }

    /// Whether every variable read by `e` is safe to keep live across any
    /// cross-block syntactic uses of `name` (never a loop-mutable variable).
    fn pure_leaves_safe(&self, b: usize, i: usize, name: &str, e: &Expr) -> bool {
        let mut vars = Vec::new();
        collect_vars(e, &mut vars);
        if vars.is_empty() {
            return true;
        }
        let Some(uses) = self.cfg.uses.get(name) else {
            return true;
        };
        let all_in_b = uses.iter().all(|u| match u {
            crate::cfg::Use::Inst(ub, ui) => *ub == b && *ui > i,
            crate::cfg::Use::Other(ub) => *ub == b,
        });
        all_in_b || !vars.iter().any(|v| self.mutable.contains(v))
    }

    /// Fold dead pure instructions (0 live uses) and zero-cost atoms (`Lit` or
    /// `Var`, e.g. `freeze`, `zext`, constant masks/shifts, `x & 0 -> 0`) into
    /// `Bind::Pure` before `straight` so they allocate no ancilla and emit no
    /// statements (#672). Populates `cached` lazily at most once per instruction.
    pub(crate) fn fold_dead_or_atom(
        &self,
        b: usize,
        i: usize,
        cached: &mut Option<Expr>,
    ) -> Result<Option<Expr>, Error> {
        let inst = &self.f.blocks[b].insts[i];
        if !is_pure_foldable(&inst.op) || !self.can_fold_uses(b, i, &inst.name) {
            return Ok(None);
        }
        if cached.is_none() {
            *cached = Some(self.expr(inst, None)?);
        }
        let e = cached.as_ref().expect("populated above");
        let fold = if !self.live_insts.contains(&(b, i)) {
            ops::size(e) <= 256 && self.pure_leaves_safe(b, i, &inst.name, e)
        } else {
            match &e.kind {
                ExprKind::Lit(_) => true,
                ExprKind::Var(v) => {
                    !self.mutable.contains(&v.text) && self.pure_leaves_safe(b, i, &inst.name, e)
                }
                _ => false,
            }
        };
        Ok(fold.then(|| cached.take().expect("populated above")))
    }

    /// Whether `e` (of `sz` nodes), instruction `i` of block `b`, is over
    /// its node cap (#779): [`MAX_PURE_NODES`], or
    /// [`MAX_BITWISE_PURE_NODES`] when `e` is bitwise, the walk already
    /// holds [`BITWISE_SPILL_VARS`] variables, and `i` has no in-place
    /// narrow `xor` form (as in `aes128::sbox`). Only a tree of exactly
    /// `MAX_BITWISE_PURE_NODES` nodes asks those.
    fn over_cap(&self, b: usize, i: usize, e: &Expr, sz: usize) -> Result<bool, Error> {
        if sz <= MAX_PURE_NODES {
            return Ok(false);
        }
        if sz > MAX_BITWISE_PURE_NODES || !is_bitwise_pure(e) {
            return Ok(true);
        }
        let spills = self.inputs.len() + self.ancillas.len() >= BITWISE_SPILL_VARS;
        Ok(!spills || self.straight(b, i, true)?.is_some())
    }

    /// Fold straight-line single-live-use pure instruction `i` of block `b`
    /// into its sole live consumer in the same block — either a later
    /// instruction (#648) or `Term::Ret` (#672) — avoiding an ancilla and its
    /// compute/uncompute pair when the expression stays small. Reuses `cached`
    /// when already built by [`Walk::fold_dead_or_atom`].
    pub(crate) fn fold_pure(
        &self,
        b: usize,
        i: usize,
        cached: &mut Option<Expr>,
    ) -> Result<Option<Expr>, Error> {
        let blk = &self.f.blocks[b];
        let inst = &blk.insts[i];
        if !is_pure_foldable(&inst.op) || !self.can_fold_uses(b, i, &inst.name) {
            return Ok(None);
        }
        let Some([only]) = self.live_uses.get(&inst.name).map(Vec::as_slice) else {
            return Ok(None);
        };
        match *only {
            crate::cfg::Use::Inst(ub, ui) if ub == b && ui > i => {
                let consumer = &blk.insts[ui];
                if cached.is_none() {
                    *cached = Some(self.expr(inst, None)?);
                }
                let e = cached.as_ref().expect("populated above");
                let sz = pure_size(e);
                if self.over_cap(b, i, e, sz)?
                    || expr_depth(e) > MAX_PURE_DEPTH
                    || !consumer_accepts_pure(&consumer.op, &inst.name, sz)
                    || !self.pure_leaves_safe(b, i, &inst.name, e)
                {
                    return Ok(None);
                }
                Ok(cached.take())
            }
            crate::cfg::Use::Other(ub) if ub == b => {
                let Term::Ret(vs) = &blk.term else {
                    return Ok(None);
                };
                let ret_hits = vs
                    .iter()
                    .filter(|o| matches!(o, Operand::Local(n) if n == &inst.name))
                    .count();
                if ret_hits != 1 {
                    return Ok(None);
                }
                if cached.is_none() {
                    *cached = Some(self.expr(inst, None)?);
                }
                let e = cached.as_ref().expect("populated above");
                let sz = pure_size(e);
                if self.over_cap(b, i, e, sz)?
                    || expr_depth(e) > MAX_PURE_DEPTH
                    || !self.pure_leaves_safe(b, i, &inst.name, e)
                {
                    return Ok(None);
                }
                Ok(cached.take())
            }
            _ => Ok(None),
        }
    }

    /// Forward a read-only run-time table load (`Op::Load` on a non-written
    /// array) whose sole syntactic use is a single `Term::Ret` operand in the
    /// same block (#683): returns `(base, len, idx)` so `embed` emits
    /// `out ^= m[base + bounded(idx)]` directly in the copy block without an
    /// ancilla or uncompute MXOR.
    pub(crate) fn fold_return_load(
        &self,
        b: usize,
        i: usize,
    ) -> Result<Option<(u32, u32, Expr)>, Error> {
        let blk = &self.f.blocks[b];
        let inst = &blk.insts[i];
        let Op::Load(a, k, x) = &inst.op else {
            return Ok(None);
        };
        let Some(m) = self.f.memory.as_ref() else {
            return Ok(None);
        };
        if m.arrays[*a].shadow.is_some() {
            return Ok(None);
        }
        let Some([crate::cfg::Use::Other(ub)]) = self.cfg.uses.get(&inst.name).map(Vec::as_slice)
        else {
            return Ok(None);
        };
        if *ub != b {
            return Ok(None);
        }
        let Term::Ret(vs) = &blk.term else {
            return Ok(None);
        };
        let ret_hits = vs
            .iter()
            .filter(|o| matches!(o, Operand::Local(n) if n == &inst.name))
            .count();
        if ret_hits != 1 {
            return Ok(None);
        }
        let idx = self.read(x, None)?.e;
        if !self.pure_leaves_safe(b, i, &inst.name, &idx) {
            return Ok(None);
        }
        let len = m.load_mask_len(*a, *k, matches!(x, Operand::Const(_)));
        Ok(Some((m.reached(*a) + k, len, idx)))
    }
}

#[cfg(test)]
mod tests {
    use super::BITWISE_SPILL_VARS;

    #[test]
    fn bitwise_spill_vars_matches_backend_last_free() {
        assert_eq!(BITWISE_SPILL_VARS, recant_backend::regs::LAST_FREE as usize);
    }
}
