//! Slice parameters with an external capacity and `i64` bounds in the
//! checker's independent LLVM reading (#466, #471).
//!
//! Shares no reading or bound code with `recant_lift::slice`: parameter
//! attributes, slice capacities, `Slice` preconditions, and topological
//! `i64` bounds `< 2^32` are checked anew on [`crate::llvm_ir::Func`].

use crate::llvm_ir::{Arg, Func, Ins, Kind};
use crate::llvm_low64::Fact;
use crate::llvm_target::Target;
use std::collections::{BTreeSet, HashMap, HashSet};

/// A read-only slice parameter given an external capacity (`len <= capacity`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice {
    /// The pointer parameter (without `%`).
    pub ptr: String,
    /// The `i64` length parameter (without `%`).
    pub len: String,
    /// The placed capacity in elements (`1..`, `capacity * elem_bytes < 2^32`).
    pub capacity: u32,
}

struct SliceParam {
    len: String,
    readonly: bool,
    elem_bytes: Option<u32>,
}

/// Read `(p, after)` (after `noalias` + `dereferenceable` was ruled out) as a
/// rustc slice parameter pair.
fn pair(name: &str, p: &str, after: Option<&str>, target: Target) -> Option<SliceParam> {
    let pt: Vec<&str> = p.split_whitespace().collect();
    if pt.first() != Some(&"ptr")
        || !["noalias", "noundef", "nonnull"]
            .iter()
            .all(|a| pt.contains(a))
    {
        return None;
    }
    let after = after?;
    let nt: Vec<&str> = after.split_whitespace().collect();
    if nt.first() != Some(&target.usize_type()) || !nt.contains(&"noundef") {
        return None;
    }
    let len = nt.last()?.strip_prefix('%')?.trim_matches('"');
    let paired = match (name.strip_suffix(".0"), len.strip_suffix(".1")) {
        (Some(a), Some(b)) => !a.is_empty() && a == b,
        _ => name
            .parse::<u32>()
            .ok()
            .filter(|k| k.to_string() == name)
            .and_then(|k| k.checked_add(1))
            .is_some_and(|n| n.to_string() == len),
    };
    if !paired {
        return None;
    }
    let (_, rest) = after.split_once(&format!("range({} 0,", target.usize_type()))?;
    let hi_s = rest.split(')').next()?.trim();
    // the bound as an unsigned word of the target's width: 2^(w - 1) bytes
    // of 1-byte elements, half of it of 2-byte ones, a quarter of 4-byte
    let mask = u64::MAX >> (64 - target.bits());
    let hi = hi_s
        .parse::<i64>()
        .map(|v| v as u64 & mask)
        .or_else(|_| hi_s.parse::<u64>())
        .ok()
        .filter(|&h| h != 0)?;
    let top = 1u64 << (target.bits() - 1);
    let elem_bytes = match hi {
        h if h == top => Some(1),
        h if h == top / 2 => Some(2),
        h if h == top / 4 => Some(4),
        h if h == top / 8 => Some(8),
        _ => None,
    };
    Some(SliceParam {
        len: len.to_string(),
        readonly: pt.contains(&"readonly"),
        elem_bytes,
    })
}

/// Read non-`dereferenceable` pointer parameter `p` (`%name`, followed by
/// `after`) as `(Slice, bytes, width)` or its refusal message.
pub(crate) fn read_param(
    name: &str,
    p: &str,
    after: Option<&str>,
    (opts, target): (&[(&str, u32)], Target),
) -> Result<(Slice, u32, u32), String> {
    let Some(sp) = pair(name, p, after, target) else {
        return Err(format!(
            "pointer parameter `%{name}` is not `noalias` with `dereferenceable`"
        ));
    };
    let Some(&(_, cap)) = opts.iter().find(|(k, _)| *k == name) else {
        return Err(format!(
            "slice parameter `%{name}` with the run-time length `%{}`: the data memory and its layout are fixed, and the IR bounds the length only by its `range`, so no layout places the slice",
            sp.len
        ));
    };
    if !sp.readonly && (target.bits() != 32 || !matches!(sp.elem_bytes, Some(2 | 4 | 8))) {
        return Err(format!(
            "mutable slice parameter `%{name}` (`&mut [T]`): only read-only `&[T]` slices are placed with a capacity"
        ));
    }
    if cap == 0 {
        return Err(format!(
            "slice capacity 0 for `%{name}`: capacity must be at least 1"
        ));
    }
    let Some(eb) = sp.elem_bytes.filter(|b| !sp.readonly || *b <= 4) else {
        return Err(format!(
            "slice parameter `%{name}` whose element size is not 1, 2 or 4 bytes"
        ));
    };
    let Some(bytes) = cap.checked_mul(eb) else {
        return Err(format!(
            "slice capacity {cap} * {eb} bytes for `%{name}` reaches 2^32"
        ));
    };
    Ok((
        Slice {
            ptr: name.to_string(),
            len: sp.len,
            capacity: cap,
        },
        bytes,
        eb * 8,
    ))
}

/// Check that `(ptr, capacity)` options have no duplicates and all name a
/// slice parameter of the function.
pub(crate) fn check_options(opts: &[(&str, u32)], slices: &[Slice]) -> Result<(), String> {
    let mut seen = HashSet::new();
    for (ptr, _) in opts {
        if ptr.contains('@') {
            continue;
        }
        if !seen.insert(*ptr) {
            return Err(format!("duplicate slice capacity for `%{ptr}`"));
        }
        if !slices.iter().any(|s| s.ptr == *ptr) {
            return Err(format!(
                "slice capacity for `%{ptr}`, which is not a slice parameter"
            ));
        }
    }
    Ok(())
}

/// Check that the lifter states the exact slice preconditions of `f`.
pub fn all_stated(f: &Func, stated: &[recant_lift::Slice]) -> Result<(), String> {
    let mut ours: Vec<(&str, &str, u32)> = f
        .slices
        .iter()
        .map(|s| (s.ptr.as_str(), s.len.as_str(), s.capacity))
        .collect();
    let mut theirs: Vec<(&str, &str, u32)> = stated
        .iter()
        .map(|s| (s.ptr.as_str(), s.len.as_str(), s.capacity))
        .collect();
    ours.sort_unstable();
    theirs.sort_unstable();
    match ours == theirs {
        true => Ok(()),
        false => Err(format!(
            "the slice preconditions are {ours:?}, the lifter states {theirs:?}"
        )),
    }
}

/// Validate `i64` parameters, constants, phis and instructions on `f` as read:
/// without slice capacities, the low-word form (`crate::llvm_low64`, #488).
pub(crate) fn check_read(f: &Func) -> Result<(), String> {
    if f.slices.is_empty() {
        return crate::llvm_low64::facts(f).map(|_| ());
    }
    for p in &f.params {
        if p.width == 64 && !f.slices.iter().any(|s| s.len == p.name) {
            return Err(format!(
                "64-bit (`i64`) parameter `%{}` is not a slice length with a capacity",
                p.name
            ));
        }
    }
    if f.rets.iter().any(|&w| w > 32) {
        return Err(
            "64-bit (`i64`) return value is not supported with slice parameters".to_string(),
        );
    }
    if let Some(m) = &f.memory
        && m.words.iter().any(|w| w.width > 32)
    {
        return Err(
            "64-bit (`i64`) memory word is not supported with slice parameters".to_string(),
        );
    }
    let slice_arr = |a: usize| {
        f.memory
            .as_ref()
            .is_some_and(|m| f.slices.iter().any(|s| s.ptr == m.arrays[a].name))
    };
    let fits32 = |a: &Arg, what: &str| match a {
        Arg::Int(k) if *k > u64::from(u32::MAX) => Err(format!(
            "64-bit (`i64`) constant {k} in {what} reaches 2^32"
        )),
        _ => Ok(()),
    };
    for b in &f.blocks {
        for p in &b.phis {
            if p.width == 64 {
                for (a, _) in &p.incoming {
                    fits32(a, &format!("phi `%{}`", p.name))?;
                }
            }
        }
        for i in &b.insts {
            if !touches_64(i) {
                continue;
            }
            let what = i.name.as_deref().unwrap_or("instruction");
            match (&i.kind, i.width) {
                (Kind::Bin { op, a, b, .. }, 64) if op == "add" => {
                    fits32(a, what)?;
                    fits32(b, what)?;
                }
                (Kind::Bin { op, a, b, .. }, 64) if op == "and" => match (a, b) {
                    (Arg::Local(_), Arg::Int(_)) | (Arg::Int(_), Arg::Local(_)) => {}
                    (Arg::Int(_), Arg::Int(_)) => {
                        fits32(a, what)?;
                        fits32(b, what)?;
                    }
                    _ => {
                        return Err(format!(
                            "64-bit `{what}` (`{:?}`) is outside the subset",
                            i.kind
                        ));
                    }
                },
                (
                    Kind::Icmp {
                        pred, w: 64, a, b, ..
                    },
                    1,
                ) if pred == "eq" || pred == "ne" => {
                    fits32(a, what)?;
                    fits32(b, what)?;
                }
                (
                    Kind::Cast {
                        op,
                        flags,
                        from: 64,
                        a,
                    },
                    1,
                ) if op == "trunc" && !flags.iter().any(|fl| fl == "nuw" || fl == "nsw") => {
                    fits32(a, what)?;
                }
                (
                    Kind::Load {
                        array,
                        idx,
                        from: 64,
                        ..
                    },
                    _,
                ) if slice_arr(*array) => {
                    fits32(idx, what)?;
                }
                _ => {
                    return Err(format!(
                        "64-bit (`i64`) instruction `{what}` is outside the subset"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn touches_64(i: &Ins) -> bool {
    i.width == 64
        || matches!(
            i.kind,
            Kind::Icmp { w: 64, .. }
                | Kind::Cast { from: 64, .. }
                | Kind::Load { from: 64, .. }
                | Kind::Store { from: 64, .. }
        )
}

/// Exact maximum of `x & mask` over `0 <= x <= ma`.
pub(crate) fn max_and(ma: u32, mask: u32) -> u32 {
    let mut best = ma & mask;
    for bit in 0..32 {
        if (ma >> bit) & 1 == 1 {
            let prefix = ma & !(((1u64 << (bit + 1)) - 1) as u32);
            let lower = ((1u64 << bit) - 1) as u32;
            best = best.max((prefix | lower) & mask);
        }
    }
    best
}

/// The fact of every 64-bit value in `f` (after loop unrolling): with slice
/// capacities a topological `u32` upper bound `M_n` ([`Fact::Below`]),
/// refusing any 64-bit value in a remaining loop or whose bound reaches
/// `2^32`; without, the low-word form ([`Fact::Low`], `crate::llvm_low64`).
pub fn bounds(f: &Func) -> Result<HashMap<String, Fact>, String> {
    if f.slices.is_empty() {
        return crate::llvm_low64::facts(f);
    }
    below(f).map(|m| m.into_iter().map(|(n, b)| (n, Fact::Below(b))).collect())
}

fn below(f: &Func) -> Result<HashMap<String, u32>, String> {
    check_read(f)?;
    let mut out = HashMap::new();
    for p in &f.params {
        if p.width == 64 {
            let s = f
                .slices
                .iter()
                .find(|s| s.len == p.name)
                .ok_or_else(|| format!("64-bit parameter `%{}` has no capacity", p.name))?;
            out.insert(p.name.clone(), s.capacity);
        }
    }
    let has_64 = !out.is_empty()
        || f.blocks
            .iter()
            .any(|b| b.phis.iter().any(|p| p.width == 64) || b.insts.iter().any(touches_64));
    if !has_64 {
        return Ok(out);
    }
    let order = topo_without_self_loops(f)?;
    let reached: BTreeSet<&str> = order.iter().map(|&b| f.blocks[b].label.as_str()).collect();
    let of =
        |out: &HashMap<String, u32>, a: &Arg, what: &str| -> Result<u32, String> {
            match a {
                Arg::Int(k) => u32::try_from(*k)
                    .map_err(|_| format!("64-bit constant {k} in {what} reaches 2^32")),
                Arg::Undef | Arg::Poison => Ok(0),
                Arg::Local(n) => out.get(n).copied().ok_or_else(|| {
                    format!("64-bit operand `%{n}` in {what} has no bound below 2^32")
                }),
            }
        };
    for b in order {
        let blk = &f.blocks[b];
        let self_loop = targets(blk).contains(&blk.label.as_str());
        for p in &blk.phis {
            if p.width != 64 {
                continue;
            }
            if self_loop {
                return Err(format!("64-bit phi `%{}` in an ununrolled loop", p.name));
            }
            let mut m = 0u32;
            for (a, from) in &p.incoming {
                if reached.contains(from.as_str()) {
                    m = m.max(of(&out, a, &format!("phi `%{}`", p.name))?);
                }
            }
            out.insert(p.name.clone(), m);
        }
        for i in &blk.insts {
            if !touches_64(i) {
                continue;
            }
            let name = i.name.as_deref().unwrap_or("instruction");
            if self_loop {
                return Err(format!(
                    "64-bit instruction `%{name}` in an ununrolled loop"
                ));
            }
            match (&i.kind, i.width) {
                (Kind::Bin { op, a, b, .. }, 64) if op == "add" => {
                    let (ma, mb) = (of(&out, a, name)?, of(&out, b, name)?);
                    let m = ma.checked_add(mb).ok_or_else(|| {
                        format!("64-bit `add` `%{name}` bound {ma} + {mb} reaches 2^32")
                    })?;
                    out.insert(name.to_string(), m);
                }
                (
                    Kind::Bin {
                        op,
                        a: Arg::Local(a),
                        b: Arg::Int(mask),
                        ..
                    },
                    64,
                )
                | (
                    Kind::Bin {
                        op,
                        a: Arg::Int(mask),
                        b: Arg::Local(a),
                        ..
                    },
                    64,
                ) if op == "and" => {
                    let ma = of(&out, &Arg::Local(a.clone()), name)?;
                    out.insert(name.to_string(), max_and(ma, *mask as u32));
                }
                (
                    Kind::Bin {
                        op,
                        a: Arg::Int(a),
                        b: Arg::Int(b),
                        ..
                    },
                    64,
                ) if op == "and" => {
                    let v = u32::try_from(*a & *b)
                        .map_err(|_| format!("64-bit `and` `%{name}` reaches 2^32"))?;
                    out.insert(name.to_string(), v);
                }
                (
                    Kind::Icmp {
                        pred, w: 64, a, b, ..
                    },
                    1,
                ) if pred == "eq" || pred == "ne" => {
                    let _ = (of(&out, a, name)?, of(&out, b, name)?);
                }
                (
                    Kind::Cast {
                        op, from: 64, a, ..
                    },
                    1,
                ) if op == "trunc" => {
                    let _ = of(&out, a, name)?;
                }
                (Kind::Load { idx, from: 64, .. }, _) => {
                    let _ = of(&out, idx, name)?;
                }
                _ => {
                    return Err(format!(
                        "64-bit instruction `%{name}` is outside the subset"
                    ));
                }
            }
        }
    }
    Ok(out)
}

fn targets(b: &crate::llvm_ir::Blk) -> Vec<&str> {
    match &b.term {
        crate::llvm_ir::Term::Br(l) => vec![l.as_str()],
        crate::llvm_ir::Term::CondBr(_, t, e) => vec![t.as_str(), e.as_str()],
        crate::llvm_ir::Term::Ret(_) | crate::llvm_ir::Term::Beyond => vec![],
    }
}

fn topo_without_self_loops(f: &Func) -> Result<Vec<usize>, String> {
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let succs = |b: usize| -> Result<Vec<usize>, String> {
        targets(&f.blocks[b])
            .into_iter()
            .filter(|&l| l != f.blocks[b].label)
            .map(|l| idx.get(l).copied().ok_or_else(|| format!("no block %{l}")))
            .collect()
    };
    let (mut seen, mut stack) = (BTreeSet::new(), vec![0usize]);
    while let Some(b) = stack.pop() {
        if b < f.blocks.len() && seen.insert(b) {
            stack.extend(succs(b)?);
        }
    }
    let mut indeg: HashMap<usize, usize> = seen.iter().map(|&b| (b, 0)).collect();
    for &b in &seen {
        for t in succs(b)? {
            if let Some(d) = indeg.get_mut(&t) {
                *d += 1;
            }
        }
    }
    let mut ready: Vec<usize> = seen.iter().copied().filter(|b| indeg[b] == 0).collect();
    ready.reverse();
    let mut out = Vec::new();
    while let Some(b) = ready.pop() {
        out.push(b);
        for t in succs(b)? {
            if let Some(d) = indeg.get_mut(&t) {
                *d -= 1;
                if *d == 0 {
                    ready.push(t);
                }
            }
        }
    }
    if out.len() != seen.len() {
        return Err("a multi-block loop remains when checking 64-bit bounds".into());
    }
    Ok(out)
}

/// Constant-offset load from slice `array` as an indexed [`Kind::Load`]
/// at index `0` (`from` = target index bits) so `oob` checks `byte_off / (w / 8) < slice_len`.
pub(crate) fn const_load(
    name: &str,
    w: u32,
    array: usize,
    byte_off: u32,
    from: u32,
) -> crate::llvm_ir::Ins {
    crate::llvm_ir::Ins {
        name: Some(name.to_string()),
        width: w,
        kind: crate::llvm_ir::Kind::Load {
            array,
            off: byte_off / (w / 8),
            base: 0,
            len: 0,
            idx: Arg::Int(0),
            from,
        },
    }
}
