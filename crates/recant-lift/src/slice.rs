//! Slice parameters with an external capacity, and `i64` values proven
//! below `2^32` (#466, #471).
//!
//! **What is a slice parameter.** After `noalias` with `dereferenceable(N)`
//! (a fixed-size array `&[T; N]`, or the first field of `(&u8, u64)`), a
//! parameter pair `(p, next)` is rustc's slice `&[T]` or `&mut [T]` when
//! `p` is `ptr` with `noalias`, `noundef` and `nonnull` (excluding
//! `{*const u8, u64}` and `Option<&[u8]>`), `next` is `i64` with `noundef`
//! and `range(i64 0, HI)` (excluding non-slice `i64` fields and zero-sized
//! elements), and their names are `<stem>.0`, `<stem>.1` or canonical
//! unnamed `%k`, `%(k + 1)`.
//!
//! **Capacity and copy-in placement.** Without a capacity option, a slice
//! is refused by name: the data memory has a fixed size. With a capacity
//! `(ptr, capacity)` from outside the IR ([`crate::lift_with`]), a
//! read-only slice (`readonly`, `&[T]`) of 1-, 2- or 4-byte elements gets
//! `capacity` data words (`capacity >= 1`, `capacity * elem_bytes < 2^32`,
//! `msize < 2^32`), and states [`Slice`] (`len <= capacity`) by name on
//! [`crate::llvm::Function::slices`] and [`crate::Lifted::slices`], as a
//! guarded panic states [`crate::panic::Panic`]. Placement is copy-in: the
//! caller places a copy of the slice in `[base, base + capacity)` (words
//! in `[len, capacity)` zeroed; two `&[T]` slices that overlap in a Rust
//! caller occupy disjoint copy-in regions, with claims on the placed
//! copies). Mutable slices (`&mut [T]`) and stores into slices are refused
//! by name: claiming `[len, capacity)` unchanged depends on the run-time
//! length.
//!
//! **`i64` values below `2^32`.** With a slice capacity, the unrolled
//! function may carry `i64` values proven below `2^32` in topological
//! order: the slice's length (`<= capacity`), `phi`, `add`, `and` with a
//! constant, `icmp eq`, `trunc i64 to i1` (no `nuw`/`nsw`), and slice
//! loads; any other `i64` parameter, constant or instruction is refused by
//! name.

use crate::error::Error;
use crate::llvm::{Bin, Function, Inst, Op, Operand, Pred};
use crate::parse::{FLAGS, Reader};
use crate::target::Target;
use std::collections::{BTreeSet, HashMap, HashSet};

/// A read-only slice parameter given a capacity from outside the IR: the
/// precondition `len <= capacity`, stated by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice {
    /// The pointer parameter (without `%`, e.g. `"data.0"` or `"0"`).
    pub ptr: String,
    /// The `i64` length parameter (without `%`, e.g. `"data.1"` or `"1"`).
    pub len: String,
    /// The placed capacity in elements (`1..`, `capacity * elem_bytes < 2^32`).
    pub capacity: u32,
}

/// What a slice parameter pair in a `define` signature carries.
#[derive(Clone, Debug)]
pub(crate) struct SliceParam {
    /// The `i64` length parameter (without `%`).
    pub(crate) len: String,
    /// Whether the pointer parameter carries `readonly` (`&[T]`).
    pub(crate) readonly: bool,
    /// Element size in bytes when it is 1, 2 or 4 (`range(i64 0, HI)`).
    pub(crate) elem_bytes: Option<u32>,
}

/// Read `(p, next)` (where `p` is pointer parameter `%name`, after
/// `noalias` + `dereferenceable` was already ruled out) as a rustc slice
/// parameter pair, its length of the target's index type (#511).
pub(crate) fn pair(name: &str, p: &str, next: Option<&str>, t: Target) -> Option<SliceParam> {
    let p_toks: Vec<&str> = p.split_whitespace().collect();
    if p_toks.first() != Some(&"ptr")
        || !["noalias", "noundef", "nonnull"]
            .iter()
            .all(|a| p_toks.contains(a))
    {
        return None;
    }
    let next = next?;
    let n_toks: Vec<&str> = next.split_whitespace().collect();
    if n_toks.first() != Some(&t.index()) || !n_toks.contains(&"noundef") {
        return None;
    }
    let len = n_toks.last()?.strip_prefix('%')?.trim_matches('"');
    if !paired_names(name, len) {
        return None;
    }
    // the length is below `2^(bits - 1)` bytes: `HI` names the element size
    let hi = range_zero_hi(next, t)?;
    let elem_bytes = [1u32, 2, 4, 8]
        .into_iter()
        .find(|b| hi == (1u64 << (t.index_bits() - 1)) / u64::from(*b));
    Some(SliceParam {
        len: len.to_string(),
        readonly: p_toks.contains(&"readonly"),
        elem_bytes,
    })
}

/// Whether `%ptr` and `%len` are rustc's `<stem>.0, <stem>.1` or canonical
/// unnamed `k, k + 1`.
fn paired_names(ptr: &str, len: &str) -> bool {
    if let (Some(a), Some(b)) = (ptr.strip_suffix(".0"), len.strip_suffix(".1")) {
        return !a.is_empty() && a == b;
    }
    ptr.parse::<u32>()
        .ok()
        .filter(|k| k.to_string() == ptr)
        .and_then(|k| k.checked_add(1))
        .is_some_and(|next| next.to_string() == len)
}

/// `HI` (unsigned, of the index type's width) from `range(IX 0, HI)` in
/// `s`, `IX` the target's index type, with `HI != 0`.
fn range_zero_hi(s: &str, t: Target) -> Option<u64> {
    let (_, after) = s.split_once(&format!("range({} 0,", t.index()))?;
    let hi_str = after.split(')').next()?.trim();
    let hi = hi_str
        .parse::<i64>()
        .map(|v| v as u64)
        .or_else(|_| hi_str.parse::<u64>())
        .ok()?
        & (u64::MAX >> (64 - t.index_bits()));
    (hi != 0).then_some(hi)
}

/// Validate a slice parameter `sp` at external capacity `cap`, returning its
/// [`Slice`] statement, placed byte length, and access bit-width.
pub(crate) fn place(
    r: &Reader,
    line: usize,
    name: &str,
    sp: SliceParam,
    cap: u32,
) -> Result<(Slice, u32, u32), Error> {
    if !sp.readonly && (r.target.index_bits() != 32 || !matches!(sp.elem_bytes, Some(2 | 4 | 8))) {
        return Err(r.unsupported(
            line,
            format!(
                "a mutable slice parameter `%{name}` (`&mut [T]`): only read-only `&[T]` slices are placed with a capacity"
            ),
        ));
    }
    if cap == 0 {
        return Err(r.unsupported(
            line,
            format!("slice capacity 0 for `%{name}`: capacity must be at least 1"),
        ));
    }
    let Some(elem_bytes) = sp.elem_bytes.filter(|b| !sp.readonly || *b <= 4) else {
        return Err(r.unsupported(
            line,
            format!("a slice parameter `%{name}` whose element size is not 1, 2 or 4 bytes"),
        ));
    };
    let Some(bytes) = cap.checked_mul(elem_bytes) else {
        return Err(r.unsupported(
            line,
            format!("slice capacity {cap} * {elem_bytes} bytes for `%{name}` reaches 2^32"),
        ));
    };
    Ok((
        Slice {
            ptr: name.to_string(),
            len: sp.len,
            capacity: cap,
        },
        bytes,
        elem_bytes * 8,
    ))
}

/// Read a non-`dereferenceable` pointer parameter `p` (`%name`, followed by
/// `next`) as either a placed read-only slice `(Slice, bytes, width)` or its
/// refusal `Error`.
pub(crate) fn read_param(
    r: &Reader,
    line: usize,
    name: &str,
    p: &str,
    next: Option<&str>,
    opts: &[(&str, u32)],
) -> Result<(Slice, u32, u32), Error> {
    if let Some(sp) = pair(name, p, next, r.target) {
        if let Some(&(_, cap)) = opts.iter().find(|(k, _)| *k == name) {
            return place(r, line, name, sp, cap);
        }
        return Err(r.unsupported(
            line,
            format!(
                "a slice parameter `%{name}` of run-time length `%{}` (`&[T]` or `&mut [T]`): the data memory has a fixed size, and the IR bounds the length only by its `range`, so the backend cannot place the slice (an array `&[T; N]` is read)",
                sp.len
            ),
        ));
    }
    Err(r.unsupported(
        line,
        format!(
            "a pointer parameter `%{name}` that is not `noalias` and `dereferenceable` (an array no other pointer reaches)"
        ),
    ))
}

/// Check that the caller's `(ptr, capacity)` slice options have no
/// duplicates and every named pointer is a slice parameter of the function.
pub(crate) fn check_options(
    r: &Reader,
    line: usize,
    opts: &[(&str, u32)],
    slices: &[Slice],
) -> Result<(), Error> {
    let mut seen = HashSet::new();
    for (ptr, _) in opts {
        if ptr.contains('@') {
            continue;
        }
        if !seen.insert(*ptr) {
            return Err(r.unsupported(line, format!("duplicate slice capacity for `%{ptr}`")));
        }
        if !slices.iter().any(|s| s.ptr == *ptr) {
            return Err(r.unsupported(
                line,
                format!("slice capacity for `%{ptr}`, which is not a slice parameter"),
            ));
        }
    }
    Ok(())
}

/// Check that every `i64` parameter is a slice length with a stated capacity.
pub(crate) fn check_params(
    r: &Reader,
    line: usize,
    params: &[(String, u32)],
    slices: &[Slice],
) -> Result<(), Error> {
    for (name, w) in params {
        if *w == 64 && !slices.iter().any(|s| s.len == *name) {
            return Err(r.unsupported(
                line,
                format!("64-bit parameter `%{name}` (not a slice length with a capacity)"),
            ));
        }
    }
    Ok(())
}

/// Check `trunc` flags on `s` when truncating from `i64` (`nuw`/`nsw` refused).
pub(crate) fn check_trunc64(
    r: &Reader,
    line: usize,
    from_text: &str,
    from: u32,
    to: u32,
) -> Result<(), Error> {
    if from != 64 {
        return Ok(());
    }
    if to != 1 {
        return Err(r.unsupported(
            line,
            format!("64-bit `trunc` to `i{to}` (only `trunc i64 to i1` is taken)"),
        ));
    }
    let flagged = from_text
        .split_whitespace()
        .take_while(|t| FLAGS.contains(t))
        .any(|t| t == "nuw" || t == "nsw");
    if flagged {
        return Err(r.unsupported(line, "64-bit `trunc` with `nuw` or `nsw`".to_string()));
    }
    Ok(())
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

/// Verify on `f` (after loop unrolling) that every `i64` value and operand
/// lies outside remaining self-loops and is proven `< 2^32` under `f.slices`.
/// Without slices, every `i64` value is a low-word value instead
/// (`crate::low64`, #488), and none has a bound.
pub(crate) fn check_bounds(f: &Function) -> Result<HashMap<String, u32>, Error> {
    if f.slices.is_empty() {
        crate::low64::check(f)?;
        return Ok(HashMap::new());
    }
    let unsupported = |line: usize, construct: String| Error::Unsupported {
        func: f.name.clone(),
        line,
        construct,
    };
    let mut bounds: HashMap<String, u32> = HashMap::new();
    for (name, w) in &f.params {
        if *w == 64 {
            let s = f
                .slices
                .iter()
                .find(|s| s.len == *name)
                .ok_or_else(|| unsupported(f.line, format!("64-bit parameter `%{name}`")))?;
            bounds.insert(name.clone(), s.capacity);
        }
    }
    let has_64 = !bounds.is_empty()
        || f.blocks.iter().any(|b| {
            b.phis.iter().any(|p| p.width == 64)
                || b.insts.iter().any(|i| i.width == 64 || i.arg_width == 64)
        });
    if !has_64 {
        return Ok(bounds);
    }
    let slice_arrays: HashSet<usize> = f
        .memory
        .as_ref()
        .map(|m| {
            m.arrays
                .iter()
                .enumerate()
                .filter(|(_, a)| f.slices.iter().any(|s| s.ptr == a.param))
                .map(|(i, _)| i)
                .collect()
        })
        .unwrap_or_default();
    let order = topo_without_self_loops(f)?;
    let reached: BTreeSet<&str> = order.iter().map(|&b| f.blocks[b].label.as_str()).collect();
    let bound_of = |bounds: &HashMap<String, u32>, op: &Operand, line: usize, what: &str| match op {
        Operand::Const(k) => Ok(*k),
        Operand::Undef => Ok(0),
        Operand::Local(n) => bounds.get(n).copied().ok_or_else(|| {
            unsupported(
                line,
                format!("64-bit operand `%{n}` in {what} not proven below 2^32"),
            )
        }),
    };
    for b in order {
        let blk = &f.blocks[b];
        let self_loop = blk.succs().contains(&blk.label.as_str());
        for p in &blk.phis {
            if p.width != 64 {
                continue;
            }
            if self_loop {
                return Err(unsupported(
                    p.line,
                    format!("64-bit phi `%{}` in a loop not unrolled", p.name),
                ));
            }
            let mut m = 0u32;
            for (op, from) in &p.incoming {
                if reached.contains(from.as_str()) {
                    m = m.max(bound_of(
                        &bounds,
                        op,
                        p.line,
                        &format!("phi `%{}`", p.name),
                    )?);
                }
            }
            bounds.insert(p.name.clone(), m);
        }
        for inst in &blk.insts {
            if inst.width != 64 && inst.arg_width != 64 {
                continue;
            }
            if self_loop {
                return Err(unsupported(
                    inst.line,
                    format!("64-bit instruction `%{}` in a loop not unrolled", inst.name),
                ));
            }
            check_inst_bound(inst, &mut bounds, &slice_arrays, &unsupported)?;
        }
    }
    Ok(bounds)
}

fn check_inst_bound(
    inst: &Inst,
    bounds: &mut HashMap<String, u32>,
    slice_arrays: &HashSet<usize>,
    unsupported: &dyn Fn(usize, String) -> Error,
) -> Result<(), Error> {
    let of = |op: &Operand| match op {
        Operand::Const(k) => Ok(*k),
        Operand::Undef => Ok(0),
        Operand::Local(n) => bounds.get(n).copied().ok_or_else(|| {
            unsupported(
                inst.line,
                format!(
                    "64-bit operand `%{n}` in `%{}` not proven below 2^32",
                    inst.name
                ),
            )
        }),
    };
    match (&inst.op, inst.width, inst.arg_width) {
        (Op::Bin(Bin::Add, a, b), 64, 64) => {
            let (ma, mb) = (of(a)?, of(b)?);
            let m = ma.checked_add(mb).ok_or_else(|| {
                unsupported(
                    inst.line,
                    format!(
                        "64-bit `add` `%{}` bound {ma} + {mb} reaches 2^32",
                        inst.name
                    ),
                )
            })?;
            bounds.insert(inst.name.clone(), m);
            Ok(())
        }
        (Op::Bin(Bin::And, Operand::Local(a), Operand::Const(mask)), 64, 64)
        | (Op::Bin(Bin::And, Operand::Const(mask), Operand::Local(a)), 64, 64) => {
            let ma = of(&Operand::Local(a.clone()))?;
            bounds.insert(inst.name.clone(), max_and(ma, *mask));
            Ok(())
        }
        (Op::Bin(Bin::And, Operand::Const(a), Operand::Const(b)), 64, 64) => {
            bounds.insert(inst.name.clone(), *a & *b);
            Ok(())
        }
        (Op::Icmp(Pred::Eq | Pred::Ne, a, b), 1, 64) => {
            let _ = (of(a)?, of(b)?);
            Ok(())
        }
        (Op::Trunc(a), 1, 64) => {
            let _ = of(a)?;
            Ok(())
        }
        (Op::Load(arr, _, x), _, 64) if slice_arrays.contains(arr) => {
            let _ = of(x)?;
            Ok(())
        }
        _ => Err(unsupported(
            inst.line,
            format!("64-bit instruction `%{}` (`{:?}`)", inst.name, inst.op),
        )),
    }
}

/// Topological block order of `f` ignoring self-loop back edges (`b -> b`);
/// any multi-block cycle is an `Unstructured` error.
fn topo_without_self_loops(f: &Function) -> Result<Vec<usize>, Error> {
    let succ = crate::unroll::successors(f)?;
    let (mut seen, mut stack) = (BTreeSet::new(), vec![0usize]);
    while let Some(b) = stack.pop() {
        if b < f.blocks.len() && seen.insert(b) {
            for &t in &succ[b] {
                if t != b {
                    stack.push(t);
                }
            }
        }
    }
    let mut indeg: HashMap<usize, usize> = seen.iter().map(|&b| (b, 0)).collect();
    for &b in &seen {
        for &t in &succ[b] {
            if t != b
                && let Some(d) = indeg.get_mut(&t)
            {
                *d += 1;
            }
        }
    }
    let mut ready: Vec<usize> = seen.iter().copied().filter(|b| indeg[b] == 0).collect();
    ready.reverse();
    let mut out = Vec::new();
    while let Some(b) = ready.pop() {
        out.push(b);
        for &t in &succ[b] {
            if t != b
                && let Some(d) = indeg.get_mut(&t)
            {
                *d -= 1;
                if *d == 0 {
                    ready.push(t);
                }
            }
        }
    }
    if out.len() != seen.len() {
        return Err(Error::Unstructured {
            func: f.name.clone(),
            msg: "a multi-block loop remains when checking 64-bit bounds".to_string(),
        });
    }
    Ok(out)
}
