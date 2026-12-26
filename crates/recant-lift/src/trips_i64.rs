//! Counted `i64` loops on 64-bit targets. Validate the original SSA
//! before changing any widths. A rotated loop must establish its first
//! access on entry. A header test instead establishes it on the body edge
//! and needs a final header visit. In both cases the back edge gives the
//! next value of exactly the phi that the test reads.

use crate::bound_facts::{invert_pred, swap_pred};
use crate::index_loop::{Interval, Values};
use crate::llvm::{Bin, Function, Op, Operand, Pred, Term};
use crate::unroll::Loop;

pub(crate) struct Count<'a> {
    pub(crate) phi: &'a str,
    pub(crate) limit: &'a Operand,
    pub(crate) body: usize,
    pub(crate) active: Interval,
    pub(crate) last: u32,
    pub(crate) strict: bool,
    pub(crate) times: usize,
}

fn condition<'a>(
    f: &'a Function,
    lp: &Loop,
    at: usize,
    tested: &str,
    values: &Values<'a>,
) -> Option<(usize, Pred, &'a Operand)> {
    let Term::CondBr(Operand::Local(c), t, e) = &f.blocks[at].term else {
        return None;
    };
    let ci = values.facts.def(c)?;
    let Op::Icmp(pred, x, y) = &ci.op else {
        return None;
    };
    if ci.arg_width != 64 || !f.blocks[at].insts.iter().any(|i| i.name == *c) {
        return None;
    }
    let inside = |label: &str| {
        lp.blocks
            .iter()
            .copied()
            .find(|&i| f.blocks[i].label == label)
    };
    let (body, stay) = match (inside(t), inside(e)) {
        (Some(b), None) => (b, *pred),
        (None, Some(b)) => (b, invert_pred(*pred)),
        _ => return None,
    };
    let (p, lim) = match (x, y) {
        (Operand::Local(a), b) if a == tested => (stay, b),
        (b, Operand::Local(a)) if a == tested => (swap_pred(stay), b),
        _ => return None,
    };
    Some((body, p, lim))
}

pub(crate) fn count<'a>(
    f: &'a Function,
    lp: &Loop,
    v: &mut Values<'a>,
) -> Result<Count<'a>, String> {
    let [latch] = lp.latches[..] else {
        return Err("expected one i64 back edge".into());
    };
    let head = &f.blocks[lp.header];
    let mut phis = head.phis.iter().filter(|p| p.width == 64);
    let p = phis.next().ok_or("no i64 induction phi")?;
    if phis.next().is_some() || p.incoming.len() != 2 {
        return Err("expected one i64 induction phi with two edges".into());
    }
    let from = &f.blocks[latch].label;
    let bad = || format!("unproven i64 back-edge step for `%{}`", p.name);
    let Some((Operand::Const(start), _)) = p.incoming.iter().find(|(_, b)| b != from) else {
        return Err(bad());
    };
    let Some((Operand::Local(next), _)) = p.incoming.iter().find(|(_, b)| b == from) else {
        return Err(bad());
    };
    let step_def = v.facts.def(next).ok_or_else(bad)?;
    if !lp
        .blocks
        .iter()
        .any(|&b| v.facts.dom[latch][b] && f.blocks[b].insts.iter().any(|i| i.name == *next))
    {
        return Err(bad());
    }
    let step = match &step_def.op {
        Op::Bin(Bin::Add, Operand::Local(x), Operand::Const(s))
        | Op::Bin(Bin::Add, Operand::Const(s), Operand::Local(x))
            if x == &p.name && *s > 0 && step_def.width == 64 =>
        {
            *s
        }
        _ => return Err(bad()),
    };
    let (header, body, pred, limit) = if let Some((b, p, l)) = condition(f, lp, latch, next, v) {
        if b != lp.header {
            return Err(bad());
        }
        (false, b, p, l)
    } else {
        let (b, p, l) = condition(f, lp, lp.header, &p.name, v).ok_or_else(bad)?;
        if b == lp.header || !v.facts.dom[latch][b] {
            return Err(bad());
        }
        (true, b, p, l)
    };
    let flags = v.flags(next);
    v.signed = pred == Pred::Slt;
    if !flags.nuw && !(v.signed && flags.nsw) {
        return Err(format!(
            "i64 induction `%{next}` lacks nuw or signed nsw overflow proof"
        ));
    }
    if !matches!(pred, Pred::Ult | Pred::Slt | Pred::Ne) {
        return Err("expected an i64 ult, slt or equality exit".into());
    }
    if let Operand::Local(n) = limit
        && lp.blocks.iter().any(|&b| {
            let b = &f.blocks[b];
            b.phis.iter().any(|p| p.name == *n) || b.insts.iter().any(|i| i.name == *n)
        })
    {
        return Err("i64 trip limit varies on the back edge".into());
    }
    if let Operand::Local(n) = limit
        && v.facts.def(n).is_some()
        && !f
            .blocks
            .iter()
            .enumerate()
            .any(|(b, block)| v.facts.dom[lp.header][b] && block.insts.iter().any(|i| i.name == *n))
    {
        return Err("i64 trip limit does not dominate the header".into());
    }
    let entry = v.facts.at_block(lp.header);
    if v.signed {
        v.signed_limit(f, limit, &entry)
            .ok_or("unproven signed i64 limit range")?;
    }
    let bound = v
        .limit(limit, &entry)
        .ok_or("unproven non-negative i64 trip limit")?;
    let strict = header || *start < bound.lo;
    if pred == Pred::Ne && (step != 1 || !strict || *start > bound.lo) {
        return Err(
            "i64 equality exit requires a reachable limit and a unit back-edge step".into(),
        );
    }
    let high = bound.hi.saturating_sub(1).max(*start);
    let last = high
        .checked_add(step)
        .ok_or("i64 back-edge overflow of a word")?;
    let span = bound.hi.saturating_sub(*start);
    let trips = span.div_ceil(step) as usize;
    let times = if header {
        trips.checked_add(1).ok_or_else(bad)?
    } else {
        trips.max(1)
    };
    if times > crate::bound::MAX_TRIPS {
        return Err(format!(
            "i64 trip count {times} exceeds the unrolling limit"
        ));
    }
    Ok(Count {
        phi: &p.name,
        limit,
        body,
        strict,
        times,
        active: Interval {
            lo: *start,
            hi: high,
        },
        last: if header { last } else { high },
    })
}
