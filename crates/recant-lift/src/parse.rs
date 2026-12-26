//! The reader for the LLVM IR text rustc writes (`--emit=llvm-ir`): it
//! finds one `define` and reads its blocks into [`crate::llvm`]. Only the
//! subset there is read; any other instruction, type, call or operand is an
//! [`Error::Unsupported`] that names it.

use crate::error::Error;
use crate::llvm::{Block, Function, Inst, Operand, Phi, Term};
use crate::parse_mode::{Matcher, Mode, Resolved};

/// The symbol of `define` line `l` when it is the function `name`: the
/// symbol `@name` itself, or for a Rust path `a::b` the legacy mangling
/// `_ZN1a1b17h<16 hex>E` or the v0 mangling `_RNvCs<disambiguator>_1a1b`
/// (`_RNvNtCs<disambiguator>_1a1m1b` for `a::m::b`, one `Nt` per module).
pub(crate) fn symbol<'l>(l: &'l str, name: &str) -> Option<&'l str> {
    let at = l.find(" @")? + 2;
    let raw = &l[at..at + l[at..].find('(')?];
    names(raw.trim_matches('"'), name).then_some(raw)
}

/// Is `sym` the symbol of function `name`: `name` itself, or for a Rust
/// path its legacy or v0 mangling ([`symbol`])? The CMOS count finds a
/// function's code in an ELF by it (recant-baseline's `kernel`).
pub fn names(sym: &str, name: &str) -> bool {
    sym == name || Matcher::new(name).matches(sym)
}

/// Read function `name` of the IR text `ir`: a symbol, or a Rust path
/// (see [`symbol`]).
pub fn function(ir: &str, name: &str) -> Result<Function, Error> {
    function_with(ir, name, &[])
}

/// [`function`], with external slice capacities `slices` (`crate::slice`).
/// When the reading refuses a function with no slice capacities, the
/// low-word `i64` reading (`crate::low64`, #488) is tried: it is taken only
/// when it reads the function and its check holds. Else the two-word `i64`
/// reading (`crate::two64`, #496) is tried, on the same terms. Else the
/// four-word `i128` reading (`crate::wide128`, #964). Else the first
/// refusal stands, with the low-word check's reason after it when that
/// reading read the function (the two-word and four-word readings add
/// nothing).
pub fn function_with(ir: &str, name: &str, slices: &[(&str, u32)]) -> Result<Function, Error> {
    let g = crate::gate_text::gate(ir).map_err(|e| crate::gate_text::error(name, e))?;
    function_with_gated(&g, name, slices)
}

/// Read function `name` of the gated IR `gated`: [`function`] without
/// repeating the module-text gate.
pub fn function_gated(gated: &crate::Gated<'_>, name: &str) -> Result<Function, Error> {
    function_with_gated(gated, name, &[])
}

/// [`function_gated`], with external slice capacities `slices` (`crate::slice`).
pub fn function_with_gated(
    gated: &crate::Gated<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Function, Error> {
    planned(gated, name, slices).map(|(f, _)| f)
}

type Planned = (Function, Vec<crate::Unrolled>);

pub(crate) fn planned(
    gated: &crate::Gated<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Planned, Error> {
    let res = Resolved::of(gated, name)?;
    let first = ordinary(gated, &res, name, slices);
    if first.is_ok() || !crate::index_loop::candidate(&res.pre, gated.target()) {
        return first.map(|f| (f, Vec::new()));
    }
    read_plan(gated, &res, name, slices, Mode::Counted).map_err(|err| match first {
        Err(Error::Unsupported {
            func,
            line,
            construct,
        }) => Error::Unsupported {
            func,
            line,
            construct: format!("{construct}. Counted loop: {err}"),
        },
        _ => err,
    })
}

fn ordinary(
    gated: &crate::Gated<'_>,
    res: &Resolved<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Function, Error> {
    let e = match read_resolved(gated, res, name, slices, Mode::Plain) {
        Err(e) if slices.is_empty() => e,
        Err(e) if gated.target().index_bits() == 32 => {
            if let Ok(f) = read_resolved(gated, res, name, slices, Mode::Two)
                && f.memory
                    .as_ref()
                    .is_some_and(|m| m.arrays.iter().any(|a| a.slice))
                && crate::two64::check_with(&f, true).is_ok()
            {
                return Ok(f);
            }
            return crate::wide128_two::or_slices(Err(e), gated, res, name, slices);
        }
        read => return read,
    };
    let refusal = match read_resolved(gated, res, name, slices, Mode::Low) {
        Ok(f) => match crate::low64::check(&f) {
            Ok(()) => return Ok(f),
            Err(low) => crate::low64::both(e, &low),
        },
        Err(_) => e,
    };
    crate::two64::read_resolved(gated, res, name)
        .or_else(|_| crate::wide128::read_gated(gated, res, name, refusal))
}

pub(crate) fn read_resolved(
    gated: &crate::Gated<'_>,
    res: &Resolved<'_>,
    name: &str,
    slices: &[(&str, u32)],
    mode: Mode,
) -> Result<Function, Error> {
    read_plan(gated, res, name, slices, mode).map(|(f, _)| f)
}

fn read_plan(
    gated: &crate::Gated<'_>,
    res: &Resolved<'_>,
    name: &str,
    slices: &[(&str, u32)],
    mode: Mode,
) -> Result<Planned, Error> {
    let (ir, target) = (gated.ir(), gated.target());
    let index = gated.index();
    let lines = index.lines();
    let (start, sym) = (res.start, res.sym);
    let mut r = Reader {
        func: name.to_string(),
        sym: sym.to_string(),
        noreturn: index.noreturn(),
        ret: crate::parse_ret::Shape::Word(32),
        counted: mode == Mode::Counted,
        allow_i64: matches!(mode, Mode::Low | Mode::Counted)
            || (!slices.is_empty() && !mode.two64()),
        low64: mode == Mode::Low,
        two64: mode.two64(),
        wide128: mode.wide128(),
        phi64: mode == Mode::WideTwo || (mode == Mode::Two && !slices.is_empty()),
        target,
        sigs: &res.sigs,
        word_shift_counts: std::collections::BTreeSet::new(),
        overflows: std::collections::HashMap::new(),
    };
    let prepared = crate::parse_body::prepare(&r, &res.pre)?;
    let body_lines: Vec<&str> = prepared.text.iter().map(String::as_str).collect();
    let body = body_lines.join("\n");
    let mut mem = crate::memory::Reading::new(ir, &body, slices);
    mem.folded = prepared.folded;
    mem.copied = prepared.copied;
    let params = r.signature(start + 1, lines[start], &mut mem);
    if let (true, crate::parse_ret::Shape::Slot(s, bytes, align, _)) = (prepared.joined, &r.ret) {
        // every run stores the joined slot's tag byte (`crate::tag_join`)
        r.ret = crate::parse_ret::Shape::Slot(s.clone(), *bytes, *align, true);
    }
    if let Some(e) = mem.refusal() {
        return Err(e);
    }
    crate::slice::check_options(&r, start + 1, slices, mem.slices())?;
    let ptrs = crate::slice_ptr::State::analyze(&r, start + 1, &body_lines, &mem.slice_arrays())?;
    let mut rets: Option<Vec<u32>> = None;
    let mut panics: Vec<(String, String)> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut open: Option<Open> = None;
    let mut instructions = 0;
    let mut end = None;
    let local = &prepared.local;
    if let Some((line, why)) = local.refused.as_ref().or(prepared.fold_refusal.as_ref()) {
        return Err(r.unsupported(*line, why.clone()));
    }
    let field_ptrs =
        crate::slice_field::analyze(&r, start + 1, lines[start], &local.lines, slices, &mut mem)?;
    if r.two64 {
        r.word_shift_counts = crate::two64::word_shift_counts(&local.lines);
    }
    for (line, raw) in local.lines.iter() {
        let line = *line;
        // the line as LLVM's grammar reads it: a tail of anything but
        // metadata attachments is refused (`crate::line`, #503)
        let text = crate::line::text(raw).map_err(|e| r.unsupported(line, e))?;
        if text == "}" {
            end = Some(line);
            break;
        }
        if text.trim().is_empty() || text.trim_start().starts_with("#dbg_") {
            // debug records describe the code; they do not change it
            continue;
        }
        if !text.starts_with(' ') {
            let label = text
                .strip_suffix(':')
                .ok_or_else(|| r.syntax(line, "expected a label"))?;
            if open.is_some() {
                return Err(r.syntax(line, "a block ends without a terminator"));
            }
            open = Some(Open::new(label));
            continue;
        }
        instructions += 1;
        if open.is_none() {
            if !blocks.is_empty() {
                return Err(r.syntax(line, "an instruction after a terminator"));
            }
            open = Some(Open::new(&crate::parse_body::implicit_entry(
                lines[start],
                sym,
            )));
        }
        let Some(b) = open.as_mut() else {
            continue;
        };
        let reread = mem.reread(text.trim());
        let text = reread.as_ref();
        if let Some(callee) = b.panic.clone() {
            // a call of a `noreturn` function ends its block
            if text != "unreachable" {
                return Err(r.syntax(line, "expected `unreachable` after a `noreturn` call"));
            }
            if blocks.is_empty() {
                // no branch can guard the entry: every run panics
                return Err(r.unsupported(line, format!("an unguarded call to `@{callee}`")));
            }
            if !b.stores.is_empty() {
                // as a result write: a store must reach the return
                return Err(r.unsupported(
                    line,
                    "a store into an array in a block that ends with no return (a panic block)"
                        .into(),
                ));
            }
            panics.push((b.label.clone(), callee));
            open = None;
            continue;
        }
        if let Some((mut term, mut ws)) = r.term(line, text, b)? {
            if let (Term::Ret(vs), Some(ws)) = (&mut term, ws.as_mut()) {
                let (more_ws, more) = mem.ret(&r, line, &b.stores)?;
                ws.extend(more_ws);
                vs.extend(more);
            } else if !b.stores.is_empty() {
                return Err(r.unsupported(line, "a store outside the block that returns".into()));
            }
            if let Some(ws) = ws
                && rets.replace(ws.clone()).is_some_and(|old| old != ws)
            {
                return Err(r.syntax(line, "two returns of different widths"));
            }
            if !matches!(term, Term::Ret(_)) && b.writes.any() {
                return Err(r.unsupported(
                    line,
                    "a result written outside the block that returns".into(),
                ));
            }
            let b = open.take().unwrap_or_else(|| Open::new(""));
            blocks.push(Block {
                label: b.label,
                phis: b.phis,
                insts: b.insts,
                term,
                term_line: line,
            });
        } else if !ptrs.line(&r, &mut mem, line, text, b)?
            && !field_ptrs.line(&r, &mut mem, line, text, b, &mut blocks)?
            && !mem.line(
                &r,
                line,
                text,
                !blocks.is_empty(),
                (&mut b.stores, &mut b.insts),
            )?
            && !r.write(line, text, b)?
        {
            r.inst(line, text, b).map_err(|e| local.explain(line, e))?;
        }
    }
    let end = end.ok_or_else(|| r.syntax(start + 1, "the function has no closing `}`"))?;
    if open.is_some() {
        return Err(r.syntax(end, "a block ends without a terminator"));
    }
    let mut params = params?;
    let slices = mem.slices().to_vec();
    if !r.counted {
        crate::slice::check_params(&r, start + 1, &params, &slices)?;
    }
    let memory = mem.finish(&r)?.map(|(m, words)| {
        params.extend(words);
        m
    });
    let mut rets = rets.ok_or_else(|| r.syntax(end, "the function never returns"))?;
    if let Some(m) = memory
        .as_ref()
        .filter(|m| m.arrays.iter().any(|a| a.shadow.is_some()))
    {
        rets = crate::store::widths(m, rets);
    }
    if rets.is_empty() {
        return Err(r.unsupported(start + 1, "a function that returns nothing".into()));
    }
    let panics = crate::panic::guard(&mut blocks, &panics, &|l, m| r.unsupported(l, m))?;
    // last, so every narrower refusal keeps its name (`crate::ptr_use`)
    crate::ptr_use::check(
        lines,
        lines[start],
        &r.sym,
        &local.lines,
        &slices,
        &field_ptrs,
    )
    .map_err(|(line, why)| r.unsupported(line, why))?;
    let mut f = Function {
        name: name.to_string(),
        line: start + 1,
        params,
        rets,
        blocks,
        instructions,
        panics,
        slices,
        memory,
        wide: r.wide128,
    };
    let plan = if r.counted {
        crate::bound_i64::prove(&mut f, &res.pre.head, &local.lines)?
    } else {
        Vec::new()
    };
    Ok((f, plan))
}

/// A block being read.
pub(crate) struct Open {
    label: String,
    pub(crate) phis: Vec<Phi>,
    pub(crate) insts: Vec<Inst>,
    /// The `noreturn` function the block has called (`crate::panic`).
    pub(crate) panic: Option<String>,
    /// Its writes of result words (`crate::parse_ret`).
    pub(crate) writes: crate::parse_ret::Writes,
    /// Its stores into arrays (`crate::memory`).
    pub(crate) stores: Vec<crate::memory::Store>,
}

impl Open {
    fn new(label: &str) -> Self {
        Open {
            label: label.trim_matches('"').to_string(),
            phis: Vec::new(),
            insts: Vec::new(),
            panic: None,
            writes: Default::default(),
            stores: Vec::new(),
        }
    }

    pub(crate) fn take_split(&mut self, next_label: String, term: Term, term_line: usize) -> Block {
        let label = std::mem::replace(&mut self.label, next_label);
        Block {
            label,
            phis: std::mem::take(&mut self.phis),
            insts: std::mem::take(&mut self.insts),
            term,
            term_line,
        }
    }
}

/// The parts of `s` between commas outside brackets and parentheses.
pub(crate) fn parts(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0i32, 0);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[from..].trim());
    out
}

/// The text inside the parentheses that open at byte `open` of `s`, and
/// the byte after the closing one.
pub(crate) fn group(s: &str, open: usize) -> Option<(&str, usize)> {
    let mut depth = 0;
    for (i, ch) in s[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[open + 1..open + i], open + i + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// The last whitespace-separated token of `s`, and the one before it.
pub(crate) fn last_two(s: &str) -> (Option<&str>, Option<&str>) {
    let mut t = s.split_whitespace().rev();
    let last = t.next();
    (t.next(), last)
}

pub(crate) struct Reader<'a> {
    /// The name the caller gave.
    func: String,
    /// The function's symbol.
    pub(crate) sym: String,
    /// The functions the module declares `noreturn` (`crate::panic`).
    pub(crate) noreturn: &'a [String],
    /// How the function returns (`crate::parse_ret`).
    pub(crate) ret: crate::parse_ret::Shape,
    /// Whether `i64` values proven `< 2^32` are read (`crate::slice`).
    pub(crate) allow_i64: bool,
    pub(crate) counted: bool,
    /// Whether `i64` values are read as low words (`crate::low64`): any
    /// 64-bit constant is held as its low word, and `shl i64`, `zext ...
    /// to i64` and `trunc i64` to any width are read.
    pub(crate) low64: bool,
    /// Whether `i64` values are read as two words (`crate::two64`).
    pub(crate) two64: bool,
    /// Whether `i128` values are read as four words (`crate::wide128`).
    pub(crate) wide128: bool,
    pub(crate) phi64: bool,
    pub(crate) word_shift_counts: std::collections::BTreeSet<String>,
    /// The module's target (`crate::target`, #511).
    pub(crate) target: crate::target::Target,
    /// The signature of each function the module defines (`crate::scall`).
    pub(crate) sigs: &'a std::collections::HashMap<String, crate::scall::Sig>,
    /// `{ i32, i1 }` checked signed overflow calls (`sadd`/`ssub`, operands).
    pub(crate) overflows: std::collections::HashMap<String, (bool, Operand, Operand)>,
}

impl Reader<'_> {
    pub(crate) fn syntax(&self, line: usize, msg: &str) -> Error {
        Error::Syntax {
            func: self.func.clone(),
            line,
            msg: msg.to_string(),
        }
    }

    pub(crate) fn unsupported(&self, line: usize, construct: String) -> Error {
        Error::Unsupported {
            func: self.func.clone(),
            line,
            construct,
        }
    }
}

/// The flags an instruction may carry before its type; they only add
/// poison cases, so the lifter ignores them.
pub(crate) const FLAGS: &[&str] = &["nuw", "nsw", "exact", "disjoint", "nneg", "samesign"];
