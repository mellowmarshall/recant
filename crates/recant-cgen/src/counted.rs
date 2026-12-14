use crate::footprint::Facts;
use crate::shape::Node;
use crate::vars::Vars;
use recant_mir::ir::{BinOp, Expr, Instr, UpdateOp};
use std::collections::BTreeSet;

pub(crate) fn range(
    facts: &Facts,
    vars: &Vars,
    entry: &Expr,
    body: &[Node<'_>],
    exit: &Expr,
    ret: &[Node<'_>],
) -> Option<(usize, u32, u32)> {
    let [
        Node::Instr(Instr::Update {
            op,
            src,
            e: Expr::Lit(1),
            ..
        }),
    ] = ret
    else {
        return None;
    };
    let x = vars.get(*src).ok()?;
    let (a, b) = (bound(vars, entry, x)?, bound(vars, exit, x)?);
    let (lo, hi) = match op {
        UpdateOp::Add if a <= b => (a, b),
        UpdateOp::Sub if a >= b => (b, a),
        _ => return None,
    };
    let mut writes = BTreeSet::new();
    for n in body {
        facts.writes_of(vars, n, &mut writes);
    }
    (!writes.contains(&x)).then_some((x, lo, hi))
}

fn bound(vars: &Vars, e: &Expr, x: usize) -> Option<u32> {
    let Expr::Bin(BinOp::Eq, l, r) = e else {
        return None;
    };
    match (&**l, &**r) {
        (Expr::Val(v), Expr::Lit(k)) if vars.get(*v).ok()? == x => Some(*k),
        _ => None,
    }
}
