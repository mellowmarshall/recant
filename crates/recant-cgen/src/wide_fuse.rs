#![doc = "Runs of updates that are one 64-bit update on a lane pair: the carry pair of `+=` and `-=`, two `^=` whose operands lift to one 64-bit value or are a lane pair, and the five updates of a rotation. Each is emitted as a `uint64_t` read of the pair, one operation and a write back. A run fuses only when its later updates do not read a lane the earlier ones define and no operand can stop."]

use crate::vars::Vars;
use crate::wide_forms::{self as forms, lit};
use crate::wide_lift::{load, pair};
use recant_mir::ir::{BinOp, Expr, Instr, UpdateOp, Value};

#[derive(Clone, Copy)]
struct Update<'a> {
    op: UpdateOp,
    dst: Value,
    src: Value,
    e: &'a Expr,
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

fn store(lanes: [usize; 2], value: &str) -> String {
    let [lo, hi] = lanes;
    let put = if hi == lo + 1 {
        format!("rc_put64(v + {lo}, rc_x);")
    } else {
        format!("v[{lo}] = (uint32_t)rc_x; v[{hi}] = (uint32_t)(rc_x >> 32);")
    };
    format!("{{ const uint64_t rc_x = {value}; {put} }}")
}

fn lanes(lo: Value, hi: Value, vars: &Vars) -> Result<Option<[usize; 2]>, String> {
    let (lo, hi) = (vars.get(lo)?, vars.get(hi)?);
    Ok((lo != hi).then_some([lo, hi]))
}

fn carry_pair(a: &Update, b: &Update, vars: &Vars) -> Result<Option<String>, String> {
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
    let rhs = pair(lo.e, upper, vars)?;
    Ok(Some(store(
        lanes,
        &format!("{} {sign} {}", load(lanes), rhs.c),
    )))
}

fn adjacent(lo: &Expr, hi: &Expr, vars: &Vars) -> Result<bool, String> {
    Ok(match (lo, hi) {
        (Expr::Val(lo), Expr::Val(hi)) => vars.get(*lo)? + 1 == vars.get(*hi)?,
        _ => false,
    })
}

fn xor_pair(a: &Update, b: &Update, vars: &Vars) -> Result<Option<String>, String> {
    if a.op != UpdateOp::Xor || b.op != UpdateOp::Xor || b.e.reads(a.dst) {
        return Ok(None);
    }
    for (lo, hi) in [(a, b), (b, a)] {
        let lifted = pair(lo.e, hi.e, vars)?;
        if !lifted.gain && !adjacent(lo.e, hi.e, vars)? {
            continue;
        }
        let Some(lanes) = lanes(lo.src, hi.src, vars)? else {
            return Ok(None);
        };
        return Ok(Some(store(
            lanes,
            &format!("{} ^ {}", load(lanes), lifted.c),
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

fn rotation(run: [Update<'_>; 5], vars: &Vars) -> Result<Option<String>, String> {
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
    let amount = crate::expr::c(&amount, vars)?;
    Ok(Some(store(
        lanes,
        &format!("{name}({}, {amount})", load(lanes)),
    )))
}

#[doc = "The C of the longest run at the start of `run` that is one 64-bit update, and its length."]
pub(crate) fn fuse(run: &[&Instr], vars: &Vars) -> Result<Option<(usize, String)>, String> {
    let mut updates = [None; 5];
    for (slot, i) in updates.iter_mut().zip(run.iter()) {
        let Some(u) = update(i) else {
            break;
        };
        *slot = Some(u);
    }
    if let [Some(r0), Some(r1), Some(r2), Some(r3), Some(r4)] = updates
        && let Some(c) = rotation([r0, r1, r2, r3, r4], vars)?
    {
        return Ok(Some((5, c)));
    }
    if let [Some(a), Some(b), ..] = updates {
        for rule in [carry_pair, xor_pair] {
            if let Some(c) = rule(&a, &b, vars)? {
                return Ok(Some((2, c)));
            }
        }
    }
    Ok(None)
}
