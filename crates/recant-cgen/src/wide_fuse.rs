#![doc = "Runs of updates that are one 64-bit update on a lane pair: the carry pair of `+=` and `-=`, two `^=` whose operands lift to one 64-bit value or are a lane pair, and the five updates of a rotation. Each is emitted as a `uint64_t` read of the pair, one operation and a write back. A run fuses only when its later updates do not read a lane the earlier ones define and no operand can stop."]

use crate::expr::c_with;
use crate::scratch::Locals;
use crate::vars::Vars;
use crate::wide_forms::{self as forms, Pair, lit};
use crate::wide_lift::{pair_with, product_factors, wide_pair_expr};
use recant_mir::ir::{BinOp, Expr, Instr, UpdateOp, Value, WideOp};

#[derive(Clone, Copy)]
struct Update<'a> {
    op: UpdateOp,
    dst: Value,
    src: Value,
    e: &'a Expr,
}

fn update_any(i: &Instr) -> Option<Update<'_>> {
    match i {
        Instr::Update { op, dst, src, e } => Some(Update {
            op: *op,
            dst: *dst,
            src: *src,
            e,
        }),
        _ => None,
    }
}

fn update(i: &Instr) -> Option<Update<'_>> {
    match i {
        Instr::Update { op, dst, src, e } if !e.can_assert() => Some(Update {
            op: *op,
            dst: *dst,
            src: *src,
            e,
        }),
        _ => None,
    }
}

pub(crate) fn is_fusable_update(i: &Instr) -> bool {
    match i {
        Instr::Update { e, .. } if !e.can_assert() => true,
        Instr::Update {
            op: UpdateOp::Xor,
            e: Expr::Wide(_, args),
            ..
        } => args.iter().all(|a| !a.can_assert()),
        _ => false,
    }
}

fn store(lanes: [usize; 2], value: &str, locals: &Locals) -> String {
    let put = locals.store64(lanes, "rc_x");
    format!("{{ const uint64_t rc_x = {value}; {put} }}")
}

fn lanes(lo: Value, hi: Value, vars: &Vars) -> Result<Option<[usize; 2]>, String> {
    let (lo, hi) = (vars.get(lo)?, vars.get(hi)?);
    Ok((lo != hi).then_some([lo, hi]))
}

fn carry_pair(
    a: &Update,
    b: &Update,
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
    let (lo, hi, sign) = match (a.op, b.op) {
        (UpdateOp::Add, UpdateOp::Add) => (a, b, "+"),
        (UpdateOp::Sub, UpdateOp::Sub) => (b, a, "-"),
        _ => return Ok(None),
    };
    let Expr::Bin(BinOp::Add, upper, carry) = hi.e else {
        return Ok(None);
    };
    let before = if sign == "+" { lo.dst } else { lo.src };
    let same_carry = if *lo.e == lit(0) {
        **carry == lit(0)
    } else if let Expr::Bin(BinOp::Lt, lhs, rhs) = &**carry {
        **lhs == Expr::Val(before) && **rhs == *lo.e
    } else {
        false
    };
    if !same_carry || upper.reads(a.dst) || lo.e.reads(a.dst) {
        return Ok(None);
    }
    let Some(lanes) = lanes(lo.src, hi.src, vars)? else {
        return Ok(None);
    };
    let rhs = pair_with(lo.e, upper, vars, locals)?;
    Ok(Some(store(
        lanes,
        &format!("{} {sign} {}", locals.load64(lanes), rhs.c),
        locals,
    )))
}

fn adjacent(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<bool, String> {
    Ok(match (lo, hi) {
        (Expr::Val(lo), Expr::Val(hi)) => vars.get(*lo)? + 1 == vars.get(*hi)?,
        _ => false,
    })
}

fn wide_xor_pair(
    a: &Update,
    b: &Update,
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
    if a.op != UpdateOp::Xor || b.op != UpdateOp::Xor || b.e.reads(a.dst) {
        return Ok(None);
    }
    for (lo, hi) in [(a, b), (b, a)] {
        let Some(expr) = wide_pair_expr(lo.e, hi.e, vars, locals)? else {
            continue;
        };
        let Some(lanes) = lanes(lo.src, hi.src, vars)? else {
            return Ok(None);
        };
        return Ok(Some(store(
            lanes,
            &format!("{} ^ {expr}", locals.load64(lanes)),
            locals,
        )));
    }
    Ok(None)
}

fn xor_pair(
    a: &Update,
    b: &Update,
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
    if a.op != UpdateOp::Xor || b.op != UpdateOp::Xor || b.e.reads(a.dst) {
        return Ok(None);
    }
    for (lo, hi) in [(a, b), (b, a)] {
        let lifted = pair_with(lo.e, hi.e, vars, locals)?;
        if !lifted.gain && !adjacent(lo.e, hi.e, vars)? {
            continue;
        }
        let Some(lanes) = lanes(lo.src, hi.src, vars)? else {
            return Ok(None);
        };
        return Ok(Some(store(
            lanes,
            &format!("{} ^ {}", locals.load64(lanes), lifted.c),
            locals,
        )));
    }
    Ok(None)
}

fn masked(u: &Update, other: Value, mask: &Expr) -> bool {
    u.op == UpdateOp::Xor
        && *u.e
            == Expr::Bin(
                BinOp::And,
                Box::new(Expr::Val(other)),
                Box::new(mask.clone()),
            )
}

fn rotation_amount(shift: &Expr, mask: &Expr) -> Option<Expr> {
    let candidates = match shift {
        Expr::Bin(BinOp::And, amount, k) if **k == lit(31) => vec![(**amount).clone()],
        Expr::Lit(s) if *s < 32 => vec![lit(*s), lit(s + 32)],
        _ => return None,
    };
    candidates
        .into_iter()
        .find(|amount| forms::rotation(amount.clone()) == [shift.clone(), mask.clone()])
}

fn swaps(run: [&Update; 3], hi: Value, mask: &Expr) -> bool {
    let [a, b, c] = run;
    masked(a, hi, mask)
        && b.src == hi
        && masked(b, a.dst, mask)
        && c.src == a.dst
        && masked(c, b.dst, mask)
}

fn rotation(run: [Update<'_>; 5], vars: &Vars, locals: &Locals) -> Result<Option<String>, String> {
    let [r0, r1, r2, r3, r4] = run;
    let (op, name, rot_lo, rot_hi, swap) = match r0.op {
        UpdateOp::Rotl => (UpdateOp::Rotl, "rc_rotl64", &r0, &r1, [&r2, &r3, &r4]),
        UpdateOp::Xor => (UpdateOp::Rotr, "rc_rotr64", &r4, &r3, [&r0, &r1, &r2]),
        _ => return Ok(None),
    };
    let (lo, hi) = (r0.src, r1.src);
    let Expr::Bin(BinOp::And, _, mask) = swap[0].e else {
        return Ok(None);
    };
    let swapped = if op == UpdateOp::Rotl {
        swap[0].src == rot_lo.dst && swaps(swap, rot_hi.dst, mask)
    } else {
        swaps(swap, hi, mask) && rot_hi.src == swap[1].dst && rot_lo.src == swap[2].dst
    };
    let read = [r0, r1, r2, r3, r4]
        .iter()
        .flat_map(|u| [u.src, u.dst])
        .any(|v| rot_lo.e.reads(v) || mask.reads(v));
    if !swapped || rot_lo.op != op || rot_hi.op != op || rot_lo.e != rot_hi.e || read {
        return Ok(None);
    }
    let Some(amount) = rotation_amount(rot_lo.e, mask) else {
        return Ok(None);
    };
    let Some(lanes) = lanes(lo, hi, vars)? else {
        return Ok(None);
    };
    let amount = c_with(&amount, vars, locals)?;
    Ok(Some(store(
        lanes,
        &format!("{name}({}, {amount})", locals.load64(lanes)),
        locals,
    )))
}

pub(crate) type WideXorSpec = (usize, String, String, Vec<usize>);
type MulHiSpec = ([usize; 2], WideOp, Pair, Pair);

#[doc = "Inspect two consecutive XOR updates on adjacent lanes `[lo, lo + 1]` (in either order) that fuse into a 64-bit XOR, returning `(lo, lo_expr_c, hi_expr_c, reads)` for same-order undo pairing."]
pub(crate) fn wide_xor_spec(
    i0: &Instr,
    i1: &Instr,
    vars: &Vars,
) -> Result<Option<WideXorSpec>, String> {
    let (Some(a), Some(b)) = (update_any(i0), update_any(i1)) else {
        return Ok(None);
    };
    if a.op != UpdateOp::Xor
        || b.op != UpdateOp::Xor
        || b.e.reads(a.dst)
        || !is_fusable_update(i0)
        || !is_fusable_update(i1)
    {
        return Ok(None);
    }
    let (va, vb) = (vars.get(a.src)?, vars.get(b.src)?);
    let (lo, lo_u, hi_u) = if vb == va + 1 {
        (va, &a, &b)
    } else if va == vb + 1 {
        (vb, &b, &a)
    } else {
        return Ok(None);
    };
    let none = Locals::none();
    let fusable = wide_xor_pair(&a, &b, vars, &none)?.is_some()
        || (!a.e.can_assert() && !b.e.can_assert() && xor_pair(&a, &b, vars, &none)?.is_some());
    if !fusable {
        return Ok(None);
    }
    let mut reads = Vec::new();
    let mut bad = None;
    for e in [lo_u.e, hi_u.e] {
        e.each_value(&mut |v| match vars.get(v) {
            Ok(k) => reads.push(k),
            Err(why) => bad = Some(why),
        });
    }
    if let Some(why) = bad {
        return Err(why);
    }
    reads.sort_unstable();
    reads.dedup();
    if reads.binary_search(&lo).is_ok() || reads.binary_search(&(lo + 1)).is_ok() {
        return Ok(None);
    }
    Ok(Some((
        lo,
        c_with(lo_u.e, vars, &none)?,
        c_with(hi_u.e, vars, &none)?,
        reads,
    )))
}

fn mul_lo_pair(
    a: &Update,
    b: &Update,
    vars: &Vars,
) -> Result<Option<([usize; 2], Pair, Pair)>, String> {
    if a.op != UpdateOp::Xor || b.op != UpdateOp::Xor || b.e.reads(a.dst) {
        return Ok(None);
    }
    for (lo, hi) in [(a, b), (b, a)] {
        if let Some((x, y)) = product_factors(lo.e, hi.e) {
            let Some(dst) = lanes(lo.src, hi.src, vars)? else {
                return Ok(None);
            };
            return Ok(Some((dst, x, y)));
        }
    }
    Ok(None)
}

fn mul_hi_pair(a: &Update, b: &Update, vars: &Vars) -> Result<Option<MulHiSpec>, String> {
    if a.op != UpdateOp::Xor || b.op != UpdateOp::Xor || b.e.reads(a.dst) {
        return Ok(None);
    }
    for (lo, hi) in [(a, b), (b, a)] {
        let (Expr::Wide(l, x), Expr::Wide(h, y)) = (lo.e, hi.e) else {
            continue;
        };
        if l.hi
            || !h.hi
            || l.op != h.op
            || !matches!(l.op, WideOp::MulHi | WideOp::SMulHi)
            || x != y
            || x.iter().any(Expr::can_assert)
        {
            continue;
        }
        let Some(dst) = lanes(lo.src, hi.src, vars)? else {
            return Ok(None);
        };
        let [a0, a1, b0, b1] = &**x;
        return Ok(Some((
            dst,
            l.op,
            [a0.clone(), a1.clone()],
            [b0.clone(), b1.clone()],
        )));
    }
    Ok(None)
}

fn exprs_read_any(exprs: [&Expr; 4], vars: &Vars, targets: [usize; 4]) -> Result<bool, String> {
    let mut hit = false;
    let mut bad = None;
    for e in exprs {
        e.each_value(&mut |v| match vars.get(v) {
            Ok(k) if targets.contains(&k) => hit = true,
            Ok(_) => {}
            Err(why) => bad = Some(why),
        });
    }
    if let Some(why) = bad {
        return Err(why);
    }
    Ok(hit)
}

#[doc = "Fuse four consecutive XOR updates computing both the low and high 64-bit halves of one 64x64->128-bit product into one `rc_smul128` / `rc_umul128` call."]
pub(crate) fn mul128_pair(
    run: [&Instr; 4],
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<String>, String> {
    let (Some(u0), Some(u1), Some(u2), Some(u3)) = (
        update_any(run[0]),
        update_any(run[1]),
        update_any(run[2]),
        update_any(run[3]),
    ) else {
        return Ok(None);
    };
    let found = if let Some((lo_dst, ax, ay)) = mul_lo_pair(&u0, &u1, vars)?
        && let Some((hi_dst, op, bx, by)) = mul_hi_pair(&u2, &u3, vars)?
    {
        Some((lo_dst, hi_dst, op, ax, ay, bx, by))
    } else if let Some((hi_dst, op, bx, by)) = mul_hi_pair(&u0, &u1, vars)?
        && let Some((lo_dst, ax, ay)) = mul_lo_pair(&u2, &u3, vars)?
    {
        Some((lo_dst, hi_dst, op, ax, ay, bx, by))
    } else {
        None
    };
    let Some((lo_dst, hi_dst, op, ax, ay, bx, by)) = found else {
        return Ok(None);
    };
    if !((ax == bx && ay == by) || (ax == by && ay == bx)) {
        return Ok(None);
    }
    if lo_dst.iter().any(|w| hi_dst.contains(w)) {
        return Ok(None);
    }
    let targets = [lo_dst[0], lo_dst[1], hi_dst[0], hi_dst[1]];
    if exprs_read_any([&ax[0], &ax[1], &ay[0], &ay[1]], vars, targets)? {
        return Ok(None);
    }
    let helper = match op {
        WideOp::SMulHi => "rc_smul128",
        WideOp::MulHi => "rc_umul128",
        _ => return Ok(None),
    };
    let a = pair_with(&ax[0], &ax[1], vars, locals)?.c;
    let b = pair_with(&ay[0], &ay[1], vars, locals)?.c;
    let cur_lo = locals.load64(lo_dst);
    let cur_hi = locals.load64(hi_dst);
    let put_lo = locals.store64(lo_dst, "rc_x0");
    let put_hi = locals.store64(hi_dst, "rc_x1");
    Ok(Some(format!(
        "{{ uint64_t rc_hi; const uint64_t rc_lo = {helper}({a}, {b}, &rc_hi); const uint64_t rc_x0 = {cur_lo} ^ rc_lo, rc_x1 = {cur_hi} ^ rc_hi; {put_lo} {put_hi} }}"
    )))
}

#[doc = "The C of the longest run at the start of `run` that is one 64-bit update, and its length."]
pub(crate) fn fuse_with(
    run: &[&Instr],
    vars: &Vars,
    locals: &Locals,
) -> Result<Option<(usize, String)>, String> {
    if run.len() >= 2
        && let (Some(a), Some(b)) = (update_any(run[0]), update_any(run[1]))
        && let Some(c) = wide_xor_pair(&a, &b, vars, locals)?
    {
        return Ok(Some((2, c)));
    }
    let mut updates = [None; 5];
    for (slot, i) in updates.iter_mut().zip(run.iter()) {
        let Some(u) = update(i) else {
            break;
        };
        *slot = Some(u);
    }
    if let [Some(r0), Some(r1), Some(r2), Some(r3), Some(r4)] = updates
        && let Some(c) = rotation([r0, r1, r2, r3, r4], vars, locals)?
    {
        return Ok(Some((5, c)));
    }
    if let [Some(a), Some(b), ..] = updates {
        for rule in [carry_pair, xor_pair] {
            if let Some(c) = rule(&a, &b, vars, locals)? {
                return Ok(Some((2, c)));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
pub(crate) fn fuse(run: &[&Instr], vars: &Vars) -> Result<Option<(usize, String)>, String> {
    fuse_with(run, vars, &Locals::none())
}
