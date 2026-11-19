//! The read-modify-write form of a store at a run-time index (#432, #482,
//! part of #51): three instructions in a row, outside loops,
//!
//! ```text
//! %x = load iW, ptr %p
//! %y = add iW %x, %c         (or `add iW %c, %x`, W in {8, 16, 32})
//! store iW %y, ptr %p
//! ```
//!
//! with one pointer `%p` into a written array of `W`-bit words (`W` in
//! `{8, 16, 32}`, `crate::store`), `%c` not `%x`, and no other use of `%x`
//! or `%y` in the function. At 32 bits the walk lifts it as
//! `h <=> m[a]; h += c; h <=> m[a]`; at narrow widths (`W < 32`, `s = 32 - W`)
//! as `h <=> m[a]; h rotl= s; h += c << s; h rotr= s; h <=> m[a]`
//! ([`crate::rules::rmw`]), `h` a fresh carrier that is 0 before and 0
//! after. Turning the low `W` bits to the top of the 32-bit word wraps the
//! addition at `2^W` without disturbing the high `32 - W` bits (`0` on clean
//! shadow words `< 2^W`), so the store keeps no history word and the load
//! and add get no ancilla. `inv(C)` runs the bracket backward, restoring the
//! prior word and returning `h` to 0.
//!
//! On narrow multi-store kernels (`arrays::huffman::count_lengths`, 16 `i16`
//! read-modify-writes), recant-smt's `lift_store_steps` discharges the shadow
//! bound `< 2^W` inductively one store at a time (`fill`, `store`, `unstore`)
//! with `Refine::Steps` whole-run fallback for counterexamples (#482).
//!
//! Any other store is `crate::store`'s, with its history word: a load or
//! an add with another use (its value is still needed), another
//! operation, another width, or an instruction between the three.
//! recant-smt's `lift_rmw` reads the form apart and proves each instance.

use crate::error::Error;
use crate::llvm::{Bin, Function, Inst, Intrinsic, Op, Operand, Pred, Term};
use crate::walk::{Role, Walk};
use recant_syntax::ast::Stmt;

/// A read-modify-write the walk found: the store's array, element and
/// index, the operand `c`, and the names of the load, the add and the
/// store.
pub(crate) struct Rmw<'f> {
    w: u32,
    array: usize,
    k: u32,
    x: &'f Operand,
    c: &'f Operand,
    names: [&'f str; 3],
}

/// How many times `%n` is an operand in `f` (instructions, phis,
/// terminators and guarded panics).
fn uses(f: &Function, n: &str) -> usize {
    let is = |o: &Operand| matches!(o, Operand::Local(m) if m == n);
    let mut count = 0;
    for b in &f.blocks {
        let phis = b
            .phis
            .iter()
            .flat_map(|p| p.incoming.iter().map(|(o, _)| o));
        let insts = b.insts.iter().flat_map(|i| i.op.operands());
        let term = match &b.term {
            Term::CondBr(c, _, _) => vec![c],
            Term::Ret(vs) => vs.iter().collect(),
            Term::Br(_) | Term::Stop => vec![],
        };
        count += phis.chain(insts).chain(term).filter(|o| is(o)).count();
    }
    count + f.panics.iter().filter(|p| is(&p.cond)).count()
}

/// The read-modify-write that starts at instruction `i` of block `b` of
/// `f`, if the three instructions there are one (the module
/// documentation).
pub(crate) fn triple(f: &Function, b: usize, i: usize) -> Option<Rmw<'_>> {
    let [ld, add, st] = f.blocks[b].insts.get(i..i + 3)? else {
        return None;
    };
    let Op::Load(array, k, x) = &ld.op else {
        return None;
    };
    let Op::Bin(Bin::Add, l, r) = &add.op else {
        return None;
    };
    let me = Operand::Local(ld.name.clone());
    let c = match (l == &me, r == &me) {
        (true, false) => r,
        (false, true) => l,
        _ => return None,
    };
    let Op::Store(a2, k2, x2, Operand::Local(v)) = &st.op else {
        return None;
    };
    let same = (*a2, *k2, x2) == (*array, *k, x) && *v == add.name;
    let w = ld.width;
    let widths = matches!(w, 8 | 16 | 32) && add.width == w && st.width == w;
    let written = f.memory.as_ref()?.arrays[*array].shadow.is_some();
    let once = uses(f, &ld.name) == 1 && uses(f, &add.name) == 1;
    (same && widths && written && once).then_some(Rmw {
        w,
        array: *array,
        k: *k,
        x,
        c,
        names: [&ld.name, &add.name, &st.name],
    })
}

impl Walk<'_> {
    /// The statements of read-modify-write `r` (the module documentation):
    /// a fresh carrier, which holds no LLVM value after them. The load and
    /// the add cite rule `rmw`.
    pub(crate) fn rmw(&mut self, r: &Rmw) -> Result<Vec<Stmt>, Error> {
        let m =
            self.f.memory.as_ref().ok_or_else(|| {
                Error::Internal(format!("the store `{}` of no array", r.names[2]))
            })?;
        let len = m.arrays[r.array].len() - r.k;
        let a =
            crate::store::bounded_address(m.reached(r.array) + r.k, len, self.read(r.x, None)?.e);
        let c = self.read(r.c, None)?.e;
        let h = self.var_for(r.names[2], Role::Carrier);
        // `h` is 0 again after them, but holds no LLVM value
        self.path.lost(&h);
        for n in &r.names[..2] {
            self.rules.insert(n.to_string(), "rmw");
        }
        Ok(crate::rules::rmw(r.w, &h, a, &c))
    }
}

/// A single-use `llvm.ctpop` immediately compared by `icmp eq 1`
/// (`ctpop.eq1`) or `icmp ult 2` (`ctpop.ult2`, #608).
pub(crate) struct CtpopCmp<'f> {
    pub(crate) eq1: bool,
    pub(crate) rule: &'static str,
    pub(crate) x: &'f Operand,
    pub(crate) pop: &'f str,
    pub(crate) cmp: &'f Inst,
}

/// The `ctpop` + `icmp` pair starting at instruction `i` of block `b` of
/// `f`, when `%p = llvm.ctpop(x)` has no other use in `f` and `i + 1` is
/// `icmp eq %p, 1` or `icmp ult %p, 2`.
pub(crate) fn ctpop_cmp(f: &Function, b: usize, i: usize) -> Option<CtpopCmp<'_>> {
    let [pop, cmp] = f.blocks[b].insts.get(i..i + 2)? else {
        return None;
    };
    let Op::Intrinsic(Intrinsic::Ctpop, args) = &pop.op else {
        return None;
    };
    let [x] = args.as_slice() else {
        return None;
    };
    let Op::Icmp(pred, a, Operand::Const(k)) = &cmp.op else {
        return None;
    };
    let (eq1, rule) = match (*pred, *k) {
        (Pred::Eq, 1) => (true, "ctpop.eq1"),
        (Pred::Ult, 2) => (false, "ctpop.ult2"),
        _ => return None,
    };
    let same = *a == Operand::Local(pop.name.clone());
    (same && uses(f, &pop.name) == 1).then_some(CtpopCmp {
        eq1,
        rule,
        x,
        pop: &pop.name,
        cmp,
    })
}
