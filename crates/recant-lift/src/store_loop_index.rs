//! Access proof for counted loops. A fixed allocation bounds the physical
//! address. A slice access also needs the live length on every iteration,
//! including the first pass through a rotated loop. Its capacity alone
//! permits addresses in the tail that must remain untouched.

use crate::index_loop::Values;
use crate::llvm::{Function, Inst, Op, Operand};
use crate::trips_i64::Count;

pub(crate) fn access(
    f: &Function,
    i: &Inst,
    v: &Values<'_>,
    count: &Count<'_>,
    active: bool,
) -> Result<(), String> {
    let (a, k, x, kind) = match &i.op {
        Op::Load(a, k, x) => (*a, *k, x, "load"),
        Op::Store(a, k, x, _) => (*a, *k, x, "store"),
        _ => return Ok(()),
    };
    let array = &f.memory.as_ref().ok_or("missing array")?.arrays[a];
    let name = &array.param;
    let bad = || format!("unproven {kind} index into `%{name}`");
    let idx = v.range(x).ok_or_else(bad)?;
    if idx.hi.checked_add(k).is_none_or(|end| end >= array.len()) {
        return Err(format!("out-of-bounds {kind} index into `%{name}`"));
    }
    if array.slice {
        let s = f.slices.iter().find(|s| &s.ptr == name).ok_or_else(bad)?;
        if !active
            || !count.strict
            || k != 0
            || !matches!(v.source(x), Operand::Local(n) if n == count.phi)
            || !v.within_len(count.limit, &s.len)
        {
            return Err(format!(
                "{kind} index into `%{name}` not proven below live length `%{}`",
                s.len
            ));
        }
    }
    if matches!(i.op, Op::Store(..)) && (array.shadow.is_none() || !active) {
        return Err(format!(
            "store into `%{name}` requires a shadow in the loop body"
        ));
    }
    Ok(())
}
