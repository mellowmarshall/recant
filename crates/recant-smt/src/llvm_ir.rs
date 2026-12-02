//! A reader of the scalar LLVM IR that rustc emits, written apart from the
//! lifter (`crates/recant-lift`): it shares no code with the lifter's
//! parser, so a misreading in one is not repeated in the other. It reads
//! integer functions of the widths `i1`, `i8`, `i16`, `i32`: the binary
//! operators with their flags, `icmp` (with `samesign`), `select`, the
//! casts with their flags, `freeze`, `phi`, `br`, `ret`, `udiv` and `urem`,
//! the intrinsics `llvm.fshl/fshr/umin/umax/smin/smax/abs/bitreverse/bswap/
//! assume`, and the `noundef` and
//! `range` attributes of parameters, results and intrinsic arguments.
//! A branch to a block that calls a `noreturn` function, then
//! `unreachable`, is read by `crate::llvm_panic`. `#dbg_` records are
//! skipped; anything else is an error naming its line.

/// A half-open range `[lo, hi)` of bit patterns of a width, wrapping when
/// `lo > hi` (LLVM's `range` attribute).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// The first pattern in the range.
    pub lo: u64,
    /// The first pattern past it.
    pub hi: u64,
}

/// An operand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arg {
    /// `%name`, without the `%`.
    Local(String),
    /// An integer constant, cut to its width.
    Int(u64),
    /// `poison`.
    Poison,
    /// `undef`.
    Undef,
}

/// A parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// Its name, without the `%`.
    pub name: String,
    /// Its width.
    pub width: u32,
    /// It has `noundef`: the caller never passes poison or undef.
    pub noundef: bool,
    /// Its `range` attribute.
    pub range: Option<Range>,
}

/// What an instruction computes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `op flags a, b` (`add sub mul and or xor shl lshr ashr udiv urem`).
    Bin {
        /// The opcode.
        op: String,
        /// Its flags (`nuw nsw exact disjoint`).
        flags: Vec<String>,
        /// The operands.
        a: Arg,
        /// The second operand.
        b: Arg,
    },
    /// `icmp [samesign] pred a, b` on operands of width `w`.
    Icmp {
        /// The predicate.
        pred: String,
        /// The `samesign` flag.
        samesign: bool,
        /// The operands' width.
        w: u32,
        /// The operands.
        a: Arg,
        /// The second operand.
        b: Arg,
    },
    /// `select c, a, b`.
    Select(Arg, Arg, Arg),
    /// `zext`, `sext` or `trunc` from width `from`, with its flags.
    Cast {
        /// The opcode.
        op: String,
        /// Its flags (`nneg nuw nsw`).
        flags: Vec<String>,
        /// The source width.
        from: u32,
        /// The operand.
        a: Arg,
    },
    /// `freeze a`.
    Freeze(Arg),
    /// A call of `llvm.<name>` (`fshl fshr umin umax smin smax abs
    /// bitreverse`), each argument with its `range` attribute; `abs`'s
    /// second argument is its `i1` flag `is_int_min_poison`.
    Intrinsic(String, Vec<(Arg, Option<Range>)>),
    /// `call void @llvm.assume(i1 a)`.
    Assume(Arg),
    /// A call of a pure scalar function the module defines (#1026,
    /// [`crate::llvm_scall`]): its symbol, each argument with its width.
    Call(String, Vec<(u32, Arg)>),
    /// Not LLVM: this reading of a branch to a panic block (a call of a
    /// `noreturn` function, `crate::llvm_panic`), at the end of the block
    /// that branches: the run panics when `c` is `on`. The block then
    /// jumps to the branch's other target.
    NoPanic {
        /// The branch condition.
        c: Arg,
        /// The value of `c` that panics.
        on: bool,
        /// The `noreturn` function.
        callee: String,
    },
    /// Not one LLVM instruction: a load at a run-time index
    /// ([`crate::llvm_mem`]), the word at data address `base + zext(idx)`
    /// of [`crate::llvm_mem::DATA`] (its low `width` bits), `idx` of width
    /// `from`, `base` the data word of element `off` of the array and
    /// `len` the array's words from there.
    Load {
        /// The array, an index of the memory's arrays.
        array: usize,
        /// The element the pointer steps from.
        off: u32,
        /// The data word of element `off`.
        base: u32,
        /// The array's words from element `off` on.
        len: u32,
        /// The index.
        idx: Arg,
        /// The index's width.
        from: u32,
    },
    /// Not one LLVM instruction either: a store at a run-time index
    /// (#387, [`crate::llvm_store`]), `val` (of the instruction's width)
    /// into the word `base + zext(idx)` of the function's own memory, the
    /// fields as [`Kind::Load`]'s. It defines no value.
    Store {
        /// The array, an index of the memory's arrays.
        array: usize,
        /// The element the pointer steps from.
        off: u32,
        /// The data word of element `off`.
        base: u32,
        /// The array's words from element `off` on.
        len: u32,
        /// The index.
        idx: Arg,
        /// The index's width.
        from: u32,
        /// The value stored.
        val: Arg,
    },
}

/// An instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ins {
    /// The value it defines (none for `llvm.assume`).
    pub name: Option<String>,
    /// The width of the value.
    pub width: u32,
    /// What it computes.
    pub kind: Kind,
}

/// A `phi`: each incoming value with the label it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phi {
    /// The value it defines.
    pub name: String,
    /// Its width.
    pub width: u32,
    /// The incoming values.
    pub incoming: Vec<(Arg, String)>,
}

/// A terminator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Term {
    /// `br label %l`.
    Br(String),
    /// `br i1 c, label %t, label %f`.
    CondBr(Arg, String, String),
    /// `ret iN v`, or the result words of an aggregate return in field
    /// order ([`crate::llvm_ret`]).
    Ret(Vec<Arg>),
    /// Not LLVM: the checker's own mark, past the last iteration of a loop
    /// it unrolled (`crate::llvm_unroll`). A run that reaches it neither
    /// returns nor arrives anywhere, and the lift certificates claim that
    /// no run reaches it.
    Beyond,
}

/// A basic block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blk {
    /// Its label.
    pub label: String,
    /// Its phis.
    pub phis: Vec<Phi>,
    /// Its other instructions.
    pub insts: Vec<Ins>,
    /// Its terminator.
    pub term: Term,
}

/// A function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Func {
    /// Its symbol.
    pub name: String,
    /// Its parameters.
    pub params: Vec<Param>,
    /// Each result word's width ([`crate::llvm_ret`]).
    pub rets: Vec<u32>,
    /// The result's `range` attribute.
    pub ret_range: Option<Range>,
    /// Its blocks, the entry first.
    pub blocks: Vec<Blk>,
    /// Its read-only slice preconditions ([`crate::llvm_slice`]).
    pub slices: Vec<crate::llvm_slice::Slice>,
    /// Its arrays and the words it touches ([`crate::llvm_mem`]): the
    /// words are its last parameters, the stored ones its last results.
    pub memory: Option<crate::llvm_mem::Memory>,
    /// The groups of a two-word reading ([`crate::llvm_two64`]): each
    /// 64-bit instruction and the 32-bit instructions in `blocks` that
    /// stand for it. Empty for every other reading.
    pub groups: Vec<crate::llvm_two64::Group>,
    /// The groups of a four-word `i128` reading ([`crate::llvm_wide128`]):
    /// each `i128` instruction and the 32-bit lines that stand for it.
    pub wide: Vec<crate::llvm_wide128::Group>,
    /// Every function it calls, transitively, each once after its own
    /// callees, read alone (`crate::llvm_scall`, #1026).
    pub callees: Vec<Func>,
}

/// The symbol a `define` line defines.
fn symbol(line: &str) -> Option<&str> {
    let at = line.find('@')?;
    let rest = &line[at + 1..];
    match rest.strip_prefix('"') {
        Some(q) => q.split('"').next(),
        None => rest.split('(').next(),
    }
}

/// Every symbol the IR defines, in order.
pub fn defines(ir: &str) -> Vec<String> {
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(symbol)
        .map(str::to_string)
        .collect()
}

/// `iN` as `N`, for the widths of the subset (`i64` only when `allow_64`).
pub(crate) fn width_with(t: &str, allow_64: bool) -> Result<u32, String> {
    match t {
        "i1" => Ok(1),
        "i8" => Ok(8),
        "i16" => Ok(16),
        "i32" => Ok(32),
        "i64" if allow_64 => Ok(64),
        _ => Err(format!("type `{t}` is outside the subset")),
    }
}

/// `iN` as `N`, for the 32-bit subset.
pub(crate) fn width(t: &str) -> Result<u32, String> {
    width_with(t, false)
}

fn mask(w: u32) -> u64 {
    if w >= 64 { u64::MAX } else { (1u64 << w) - 1 }
}

/// A constant or a value at width `w`.
pub(crate) fn arg(t: &str, w: u32) -> Result<Arg, String> {
    let t = t.trim();
    Ok(match t {
        "poison" => Arg::Poison,
        "undef" => Arg::Undef,
        "true" => Arg::Int(1),
        "false" => Arg::Int(0),
        _ => match t.strip_prefix('%') {
            Some(n) => Arg::Local(n.trim_matches('"').to_string()),
            None => {
                let v: i64 = t.parse().map_err(|_| format!("operand `{t}`"))?;
                Arg::Int((v as u64) & mask(w))
            }
        },
    })
}

/// Split at the commas outside parentheses and brackets.
pub(crate) fn split_top(s: &str) -> Vec<&str> {
    let (mut depth, mut start, mut out) = (0i32, 0, Vec::new());
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    if !s[start..].trim().is_empty() {
        out.push(s[start..].trim());
    }
    out
}

/// The `range(iN lo, hi)` attribute in `s`, if any.
pub(crate) fn range(s: &str) -> Result<Option<Range>, String> {
    range_with(s, false)
}

pub(crate) fn range_with(s: &str, allow_64: bool) -> Result<Option<Range>, String> {
    let Some(at) = s.find("range(") else {
        return Ok(None);
    };
    let inner = s[at + 6..].split(')').next().unwrap_or_default();
    let (ty, bounds) = inner.trim().split_once(' ').ok_or("range")?;
    let w = width_with(ty, allow_64)?;
    let (lo, hi) = bounds.split_once(',').ok_or("range bounds")?;
    let cut = |b: &str| match arg(b, w)? {
        Arg::Int(v) => Ok(v),
        _ => Err(format!("range bound `{b}`")),
    };
    Ok(Some(Range {
        lo: cut(lo)?,
        hi: cut(hi)?,
    }))
}

/// The text between the parenthesis at `open` and its match.
pub(crate) fn parens(s: &str, open: usize) -> Result<&str, String> {
    let mut depth = 0;
    for (i, c) in s[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(&s[open + 1..open + i]);
                }
            }
            _ => {}
        }
    }
    Err("unbalanced parentheses".to_string())
}

/// The text of the function whose `define` is line `at` of `ir`, up to
/// its closing `}`.
fn function_text(ir: &str, at: usize) -> &str {
    let (mut off, mut start) = (0, 0);
    for (k, l) in ir.split_inclusive('\n').enumerate() {
        if k == at {
            start = off;
        }
        off += l.len();
        if k > at && l.starts_with('}') {
            break;
        }
    }
    &ir[start..off]
}

pub use crate::llvm_gate_text::{Gated, gate};

/// Read function `@symbol` of `ir`.
pub fn read(ir: &str, symbol_name: &str) -> Result<Func, String> {
    read_with(ir, symbol_name, &[])
}

/// Read function `@symbol` of `ir` with external slice capacities `slices`.
/// A function with no capacities that this reading refuses is read again
/// with `i64` (#488): taken only when the low-word form holds on it
/// (`crate::llvm_low64`, checked at the end of the reading). Else it is
/// read as two-word `i64` values (#496, `crate::llvm_two64`), on the same
/// terms. Else it is read as four-word `i128` values (#964,
/// `crate::llvm_wide128`). Else the first refusal stands, with the
/// low-word check's reason after it when that reading read the function
/// (the two-word and four-word readings add nothing).
pub fn read_with(ir: &str, symbol_name: &str, slices: &[(&str, u32)]) -> Result<Func, String> {
    read_with_gated(&gate(ir)?, symbol_name, slices)
}

/// Read function `@symbol` of the gated IR `gated` ([`gate`]).
pub fn read_gated(gated: &Gated<'_>, symbol_name: &str) -> Result<Func, String> {
    read_with_gated(gated, symbol_name, &[])
}

/// [`read_gated`] with external slice capacities `slices`.
pub fn read_with_gated(
    gated: &Gated<'_>,
    symbol_name: &str,
    slices: &[(&str, u32)],
) -> Result<Func, String> {
    let f = read_alone(gated, symbol_name, slices)?;
    crate::llvm_scall::with_callees(gated, f)
}

/// [`read_with_gated`] with no callee read (`crate::llvm_scall`).
pub(crate) fn read_alone(
    gated: &Gated<'_>,
    symbol_name: &str,
    slices: &[(&str, u32)],
) -> Result<Func, String> {
    let checked = |f: Func| crate::llvm_slice::check_read(&f).map(|()| f);
    match read_at_gated(gated, symbol_name, slices, (!slices.is_empty(), false)).and_then(checked) {
        Err(e) if slices.is_empty() => {
            let refusal = match read_at_gated(gated, symbol_name, slices, (true, false))
                .and_then(checked)
            {
                Err(low) if low.starts_with(crate::llvm_low64::REFUSED) => format!("{e}; {low}"),
                Err(_) => e,
                read => return read,
            };
            crate::llvm_two64::read_gated(gated, symbol_name)
                .or_else(|_| crate::llvm_wide128::read_gated(gated, symbol_name))
                .map_err(|_| refusal)
        }
        read => crate::llvm_two64::or_slices(read, gated, symbol_name, slices),
    }
}

/// The reading of `@symbol` in `gated`, `i64` read when `allow_64` and
/// `i128` as four words when `wide` (`crate::llvm_wide128`), before
/// the checks of its 64-bit values (`crate::llvm_slice::check_read`).
pub(crate) fn read_at_gated(
    gated: &Gated<'_>,
    symbol_name: &str,
    slices: &[(&str, u32)],
    (allow_64, wide): (bool, bool),
) -> Result<Func, String> {
    let (ir, target) = (gated.ir(), gated.target());
    let lines: Vec<&str> = ir.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("define ") && symbol(l) == Some(symbol_name))
        .ok_or_else(|| format!("no function @{symbol_name}"))?;
    let head = lines[at];
    let end = lines[at + 1..]
        .iter()
        .position(|l| l.starts_with('}'))
        .map_or(lines.len(), |e| at + 2 + e);
    // the lines read (`crate::llvm_body`): panic setup dropped, the gate,
    // loops folded and the local arrays rewritten, before any reading
    let noreturn = crate::llvm_panic::noreturn(ir);
    let b = crate::llvm_body::read(
        ir,
        (&lines[at..end], at),
        &noreturn,
        target,
        (allow_64, wide),
    )?;
    let fn_lines: Vec<&str> = b.lines.iter().map(String::as_str).collect();
    let sym_at = head.find('@').ok_or("no symbol")?;
    let ret_range = range(&head[..sym_at])?;
    let open =
        sym_at + 1 + symbol_name.len() + usize::from(head[sym_at + 1..].starts_with('"')) * 2;
    let params_text = split_top(parens(&b.lines[0], open)?);
    let shape = crate::llvm_ret::shape(&head[..sym_at], params_text.first().copied())?;
    let two = allow_64 && (slices.is_empty() || wide || target.bits() == 32);
    let slot = matches!(shape, crate::llvm_ret::Shape::Slot(..));
    let body = b.text.as_deref().unwrap_or(function_text(ir, at));
    let mut mem = crate::llvm_mem::Reader::new(ir, body, slices, target, two);
    mem.folded = b.folded == Ok(true);
    let mut params = Vec::new();
    let ps = &params_text[usize::from(slot)..];
    for (k, p) in ps.iter().enumerate() {
        if !mem.param(p, ps.get(k + 1).copied())? {
            params.push(param(p, allow_64)?);
        }
    }
    crate::llvm_slice::check_options(slices, mem.slices())?;
    let ptrs = crate::llvm_slice_ptr::State::analyze((at, target), body, &mem.slice_arrays())?;
    // every function passed the gate above (#509); a function
    // `llvm_alloca` rewrites keeps to #503's narrower shapes too, then
    // every function the rule of one name (#503)
    let (rewritten, left) = b.alloca?;
    b.folded?;
    if let Some(x) = crate::llvm_names::twice(head, &fn_lines[1..]) {
        return Err(format!("`%{x}` is defined twice"));
    }
    let (mut writes, mut rets) = (crate::llvm_ret::Writes::default(), None::<Vec<u32>>);
    let mut blocks = Vec::new();
    let mut cur: Option<(String, Vec<Phi>, Vec<Ins>)> = None;
    // the panic blocks (label, callee), and the current block's call of a
    // `noreturn` function
    let (mut panics, mut called): (Vec<(String, String)>, Option<String>) = (Vec::new(), None);
    let why = |n: usize, e: String| match left.get(&n) {
        Some(w) => format!("{e} ({w})"),
        None => e,
    };
    for (n, raw) in rewritten.iter() {
        let (n, raw) = (*n, raw.as_str());
        if raw.starts_with('}') {
            if cur.is_some() {
                return Err(format!("line {n}: a block without a terminator"));
            }
            let fn_slices = mem.slices().to_vec();
            let memory = std::mem::take(&mut mem).end()?.map(|(m, words)| {
                params.extend(words);
                m
            });
            if let Some(m) = &memory {
                m.place(&mut blocks);
            }
            let mut rets = rets.ok_or("the function never returns")?;
            if let Some(m) = memory.as_ref().filter(|m| m.written()) {
                rets = crate::llvm_store::widths(m, rets);
            }
            if rets.is_empty() {
                return Err("a function that returns nothing".to_string());
            }
            crate::llvm_ptr_use::check(&params_text, &rewritten)?;
            let func = Func {
                name: symbol_name.to_string(),
                params,
                rets,
                ret_range,
                blocks: crate::llvm_panic::guard(blocks, &panics)?,
                slices: fn_slices,
                memory,
                groups: Vec::new(),
                wide: b.wide,
                callees: Vec::new(),
            };
            return Ok(func);
        }
        // the line as LLVM's grammar reads it: a tail of anything but
        // metadata attachments is refused (`crate::llvm_tail`, #503)
        let text = crate::llvm_tail::text(raw).map_err(|e| format!("line {n}: {e}"))?;
        let text = mem.reread(text.trim().to_string());
        if text.is_empty() || text.starts_with("#dbg_") {
            continue;
        }
        if !raw.starts_with(char::is_whitespace) {
            let label = text
                .strip_suffix(':')
                .ok_or(format!("line {n}: `{text}`"))?;
            if let Some(w) = writes.what() {
                return Err(format!(
                    "line {n}: {w} in a block that ends with no return (a panic block)"
                ));
            }
            if mem.storing() {
                return Err(format!(
                    "line {n}: a store into an array in a block that ends with no return (a panic block)"
                ));
            }
            cur = Some((label.trim_matches('"').to_string(), Vec::new(), Vec::new()));
            continue;
        }
        if cur.is_none() && !blocks.is_empty() {
            return Err(format!("line {n}: an instruction after a terminator"));
        }
        let (label, phis, insts) =
            cur.get_or_insert_with(|| (entry_slot(&params_text), Vec::new(), Vec::new()));
        let line_err = |e: String| format!("line {n}: {e}: `{text}`");
        let (name, rest) = match text.split_once(" = ") {
            Some((v, r)) if v.starts_with('%') => (Some(v[1..].trim_matches('"')), r),
            _ => (None, text.as_str()),
        };
        let (op, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        if ptrs
            .line(&mut mem, name, op, tail, (phis, insts))
            .map_err(line_err)?
        {
            continue;
        }
        if mem.line(name, op, tail).map_err(line_err)? {
            insts.extend(mem.access.take());
            continue;
        }
        if writes
            .line((&shape, target, two), name, op, tail)
            .map_err(line_err)?
        {
            continue;
        }
        let read = match (name, op) {
            (None, "ret") => {
                let (mut t, mut ws) = writes.ret(&shape, tail).map_err(line_err)?;
                let (more, more_ws) = mem.ret().map_err(line_err)?;
                if let Term::Ret(vs) = &mut t {
                    vs.extend(more);
                }
                ws.extend(more_ws);
                if rets.replace(ws.clone()).is_some_and(|old| old != ws) {
                    return Err(format!("line {n}: two returns of different widths"));
                }
                writes = Default::default();
                crate::llvm_line::Line::Term(t)
            }
            _ if mem.storing() && op == "br" => {
                return Err(format!(
                    "line {n}: a store into an array in a block that branches, not the block that returns"
                ));
            }
            _ if writes.what().is_some() && op == "br" => {
                let w = writes.what().unwrap_or_default();
                return Err(format!(
                    "line {n}: {w} in a block that branches, not the block that returns"
                ));
            }
            _ => crate::llvm_line::line_with(&text, allow_64).map_err(|e| why(n, line_err(e)))?,
        };
        if called.is_some() && !matches!(read, crate::llvm_line::Line::Unreachable) {
            return Err(format!(
                "line {n}: a `noreturn` call is not followed by `unreachable`"
            ));
        }
        match read {
            crate::llvm_line::Line::Call(f) if noreturn.contains(&f) => called = Some(f),
            crate::llvm_line::Line::Call(f) => {
                let e = format!("line {n}: a call of @{f}, not an intrinsic or `noreturn`");
                return Err(why(n, e));
            }
            crate::llvm_line::Line::Unreachable => {
                let f = called
                    .take()
                    .ok_or(format!("line {n}: `unreachable` after no `noreturn` call"))?;
                if mem.storing() {
                    return Err(format!(
                        "line {n}: a store into an array in a block that ends with no return (a panic block)"
                    ));
                }
                if blocks.is_empty() {
                    return Err(format!(
                        "line {n}: the entry block calls @{f}: every run panics"
                    ));
                }
                panics.push((std::mem::take(label), f));
                std::mem::take(phis);
                std::mem::take(insts);
                cur = None;
            }
            crate::llvm_line::Line::Phi(p) => phis.push(p),
            crate::llvm_line::Line::Ins(i) => insts.push(i),
            crate::llvm_line::Line::Term(term) => {
                blocks.push(Blk {
                    label: std::mem::take(label),
                    phis: std::mem::take(phis),
                    insts: std::mem::take(insts),
                    term,
                });
                cur = None;
            }
            crate::llvm_line::Line::Skip => {}
        }
    }
    Err(format!("@{symbol_name} has no closing brace"))
}

fn entry_slot(ps: &[&str]) -> String {
    ps.iter()
        .filter_map(|p| p.split_whitespace().last()?.strip_prefix('%'))
        .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|d| d.parse::<u32>().ok())
        .fold(0u64, |acc, v| acc.max(u64::from(v) + 1))
        .to_string()
}

fn param(p: &str, allow_64: bool) -> Result<Param, String> {
    let toks: Vec<&str> = p.split_whitespace().collect();
    let name = toks
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .ok_or(format!("parameter `{p}` has no name"))?;
    Ok(Param {
        name: name.trim_matches('"').to_string(),
        width: width_with(toks[0], allow_64)?,
        noundef: toks.contains(&"noundef"),
        range: range_with(p, allow_64)?,
    })
}
