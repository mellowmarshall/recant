//! The reader for the LLVM IR text rustc writes (`--emit=llvm-ir`): it
//! finds one `define` and reads its blocks into [`crate::llvm`]. Only the
//! subset there is read; any other instruction, type, call or operand is an
//! [`Error::Unsupported`] that names it.

use crate::error::Error;
use crate::llvm::{Block, Function, Inst, Operand, Phi, Term};
use crate::parse_mode::Mode;

/// The symbol of `define` line `l` when it is the function `name`: the
/// symbol `@name` itself, or for a Rust path `a::b` the legacy mangling
/// `_ZN1a1b17h<16 hex>E` or the v0 mangling `_RNvCs<disambiguator>_1a1b`
/// (`_RNvNtCs<disambiguator>_1a1m1b` for `a::m::b`, one `Nt` per module).
fn symbol<'l>(l: &'l str, name: &str) -> Option<&'l str> {
    let at = l.find(" @")? + 2;
    let raw = &l[at..at + l[at..].find('(')?];
    names(raw.trim_matches('"'), name).then_some(raw)
}

/// Is `sym` the symbol of function `name`: `name` itself, or for a Rust
/// path its legacy or v0 mangling ([`symbol`])? The CMOS count finds a
/// function's code in an ELF by it (recant-baseline's `kernel`).
pub fn names(sym: &str, name: &str) -> bool {
    if sym == name {
        return true;
    }
    let segs: Vec<&str> = name.split("::").collect();
    let path: String = segs.iter().map(|s| format!("{}{s}", s.len())).collect();
    let legacy = sym
        .strip_prefix("_ZN")
        .and_then(|r| r.strip_prefix(path.as_str()))
        .and_then(|r| r.strip_prefix("17h"))
        .and_then(|r| r.strip_suffix('E'))
        .is_some_and(|h| h.len() == 16 && h.chars().all(|c| c.is_ascii_hexdigit()));
    // v0: the function in the value namespace (`Nv`), each module between
    // it and the crate root in the type namespace (`Nt`), the crate (`C`)
    let nesting = "Nt".repeat(segs.len().saturating_sub(2));
    let v0 = segs.len() >= 2
        && sym
            .strip_prefix("_RNv")
            .and_then(|r| r.strip_prefix(nesting.as_str()))
            .and_then(|r| r.strip_prefix('C'))
            .map(|r| {
                r.strip_prefix('s')
                    .and_then(|r| r.split_once('_'))
                    .map_or(r, |(_, r)| r)
            })
            .is_some_and(|r| r == path);
    legacy || v0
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
    let e = match read_gated(gated, name, slices, Mode::Plain) {
        Err(e) if slices.is_empty() => e,
        Err(e) if gated.target().index_bits() == 32 => {
            if let Ok(f) = read_gated(gated, name, slices, Mode::Two)
                && f.memory
                    .as_ref()
                    .is_some_and(|m| m.arrays.iter().any(|a| a.slice && a.shadow.is_some()))
                && crate::two64::check_with(&f, true).is_ok()
            {
                return Ok(f);
            }
            return crate::wide128_two::or_slices(Err(e), gated, name, slices);
        }
        read => return read,
    };
    let refusal = match read_gated(gated, name, slices, Mode::Low) {
        Ok(f) => match crate::low64::check(&f) {
            Ok(()) => return Ok(f),
            Err(low) => crate::low64::both(e, &low),
        },
        Err(_) => e,
    };
    crate::two64::read_gated(gated, name)
        .or_else(|_| crate::wide128::read_gated(gated, name, refusal))
}

pub(crate) fn read_gated(
    gated: &crate::Gated<'_>,
    name: &str,
    slices: &[(&str, u32)],
    mode: Mode,
) -> Result<Function, Error> {
    let (ir, target) = (gated.ir(), gated.target());
    let lines: Vec<&str> = ir.lines().collect();
    let (start, sym) = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("define "))
        .find_map(|(i, l)| symbol(l, name).map(|s| (i, s)))
        .ok_or_else(|| Error::NoFunction(name.to_string()))?;
    // one function of that name (a Rust path may match two symbols)
    let matches = lines
        .iter()
        .filter(|l| l.starts_with("define ") && symbol(l, name).is_some());
    if matches.count() > 1 {
        return Err(Error::Unsupported {
            func: name.to_string(),
            line: start + 1,
            construct: format!("{} `{name}`", crate::gate_text::TWICE),
        });
    }
    let mut r = Reader {
        func: name.to_string(),
        sym: sym.to_string(),
        noreturn: crate::panic::noreturn(ir),
        ret: crate::parse_ret::Shape::Word(32),
        allow_i64: mode == Mode::Low || (!slices.is_empty() && !mode.two64()),
        low64: mode == Mode::Low,
        two64: mode.two64(),
        wide128: mode.wide128(),
        target,
        sigs: crate::scall::signatures(ir, start),
    };
    // the return shape first (the body's result writes need it); a
    // refused signature is reported after the body's own refusals
    let body_lines = lines[start..]
        .iter()
        .position(|l| l.starts_with('}'))
        .map_or(&lines[start..], |n| &lines[start..=start + n]);
    // the lines the reading reads (`crate::parse_body`): the gate's, a
    // fold's and the local arrays' passes before any reading
    let prepared = crate::parse_body::prepare(&r, ir, start, body_lines)?;
    let body_lines: Vec<&str> = prepared.text.iter().map(String::as_str).collect();
    let body = body_lines.join("\n");
    let mut mem = crate::memory::Reading::new(ir, &body, slices);
    mem.folded = prepared.folded;
    let params = r.signature(start + 1, lines[start], &mut mem);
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
            open = Some(Open::new(&implicit_entry(lines[start], sym)));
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
    crate::slice::check_params(&r, start + 1, &params, &slices)?;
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
    crate::ptr_use::check(lines[start], &r.sym, &local.lines)
        .map_err(|(line, why)| r.unsupported(line, why))?;
    Ok(Function {
        name: name.to_string(),
        line: start + 1,
        params,
        rets,
        blocks,
        instructions,
        panics,
        slices,
        memory,
    })
}

/// The label LLVM gives an entry block written without one: the next
/// number after the unnamed parameters (`%0`, `%1`, ...).
fn implicit_entry(def: &str, sym: &str) -> String {
    let args = def
        .find(&format!("@{sym}("))
        .and_then(|i| group(def, i + sym.len() + 1))
        .map_or("", |(a, _)| a);
    parts(args)
        .iter()
        .filter_map(|p| last_two(p).1?.strip_prefix('%'))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|n| n.parse::<u32>().ok().map(|v| u64::from(v) + 1))
        .max()
        .unwrap_or(0)
        .to_string()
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

/// A terminator, with the result widths when it is a return.
type Ended = (Term, Option<Vec<u32>>);

pub(crate) struct Reader {
    /// The name the caller gave.
    func: String,
    /// The function's symbol.
    sym: String,
    /// The functions the module declares `noreturn` (`crate::panic`).
    pub(crate) noreturn: Vec<String>,
    /// How the function returns (`crate::parse_ret`).
    pub(crate) ret: crate::parse_ret::Shape,
    /// Whether `i64` values proven `< 2^32` are read (`crate::slice`).
    pub(crate) allow_i64: bool,
    /// Whether `i64` values are read as low words (`crate::low64`): any
    /// 64-bit constant is held as its low word, and `shl i64`, `zext ...
    /// to i64` and `trunc i64` to any width are read.
    pub(crate) low64: bool,
    /// Whether `i64` values are read as two words (`crate::two64`).
    pub(crate) two64: bool,
    /// Whether `i128` values are read as four words (`crate::wide128`).
    pub(crate) wide128: bool,
    /// The module's target (`crate::target`, #511).
    pub(crate) target: crate::target::Target,
    /// The signature of each function the module defines (`crate::scall`).
    pub(crate) sigs: std::collections::HashMap<String, crate::scall::Sig>,
}

impl Reader {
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

    /// The width of an integer type of the subset (`1 | 8 | 16 | 32`).
    pub(crate) fn ty(&self, line: usize, t: Option<&str>) -> Result<u32, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected a type"))?;
        match t.strip_prefix('i').and_then(|w| w.parse::<u32>().ok()) {
            Some(w @ (1 | 8 | 16 | 32)) => Ok(w),
            _ => Err(self.unsupported(line, format!("type `{t}`"))),
        }
    }

    /// [`ty`], plus `i64` when slice capacities are present.
    pub(crate) fn ty_val(&self, line: usize, t: Option<&str>) -> Result<u32, Error> {
        if self.allow_i64 && t == Some("i64") {
            return Ok(64);
        }
        self.ty(line, t)
    }

    /// An operand of width `w` (for `w == 64`, constants must be `< 2^32`).
    pub(crate) fn operand(&self, line: usize, t: Option<&str>, w: u32) -> Result<Operand, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected an operand"))?;
        if let Some(n) = t.strip_prefix('%') {
            return Ok(Operand::Local(n.trim_matches('"').to_string()));
        }
        let mask = crate::ops::mask(w);
        match t {
            "true" => Ok(Operand::Const(1)),
            "false" => Ok(Operand::Const(0)),
            "poison" | "undef" => Ok(Operand::Undef),
            _ if w == 64 => match t
                .parse::<i64>()
                .map(|v| v as u64)
                .or_else(|_| t.parse::<u64>())
            {
                Ok(v) if v <= u64::from(u32::MAX) || self.low64 => Ok(Operand::Const(v as u32)),
                Ok(_) => {
                    Err(self.unsupported(line, format!("64-bit constant `{t}` at or above 2^32")))
                }
                Err(_) => Err(self.unsupported(line, format!("operand `{t}`"))),
            },
            _ => match t.parse::<i64>() {
                // two's complement, cut to the width
                Ok(v) => Ok(Operand::Const(v as u32 & mask)),
                Err(_) => Err(self.unsupported(line, format!("operand `{t}`"))),
            },
        }
    }

    /// Operand of `and i64` alongside a local operand: a 64-bit constant
    /// may carry high bits because the local is proven `< 2^32`.
    pub(crate) fn operand_and64(&self, line: usize, t: Option<&str>) -> Result<Operand, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected an operand"))?;
        if t.starts_with('%') || matches!(t, "true" | "false" | "poison" | "undef") {
            return self.operand(line, Some(t), 64);
        }
        match t
            .parse::<i64>()
            .map(|v| v as u64)
            .or_else(|_| t.parse::<u64>())
        {
            Ok(v) => Ok(Operand::Const(v as u32)),
            Err(_) => Err(self.unsupported(line, format!("operand `{t}`"))),
        }
    }

    /// A typed operand `ty [attrs] op`: its width and operand.
    pub(crate) fn typed(&self, line: usize, s: &str) -> Result<(u32, Operand), Error> {
        let first = s.split_whitespace().find(|t| !FLAGS.contains(t));
        let w = self.ty(line, first)?;
        let (_, last) = last_two(s);
        Ok((w, self.operand(line, last, w)?))
    }

    /// [`typed`], allowing `i64` when slice capacities are present.
    pub(crate) fn typed_val(&self, line: usize, s: &str) -> Result<(u32, Operand), Error> {
        let first = s.split_whitespace().find(|t| !FLAGS.contains(t));
        let w = self.ty_val(line, first)?;
        let (_, last) = last_two(s);
        Ok((w, self.operand(line, last, w)?))
    }

    /// The parameters of a `define` line; its return shape is kept in
    /// `self.ret` (`crate::parse_ret`).
    fn signature(
        &mut self,
        line: usize,
        def: &str,
        mem: &mut crate::memory::Reading,
    ) -> Result<Vec<(String, u32)>, Error> {
        let at = def
            .find(&format!("@{}(", self.sym))
            .ok_or_else(|| self.syntax(line, "expected `@name(`"))?;
        let open = at + self.sym.len() + 1;
        let (args, _) = group(def, open).ok_or_else(|| self.syntax(line, "unclosed `(`"))?;
        let args: Vec<&str> = parts(args).into_iter().filter(|p| !p.is_empty()).collect();
        self.ret = self.shape(line, &def[..at], args.first().copied())?;
        let slot = matches!(self.ret, crate::parse_ret::Shape::Slot(..));
        let mut params = Vec::new();
        let args = &args[usize::from(slot)..];
        for (k, p) in args.iter().copied().enumerate() {
            if mem.param(self, line, p, args.get(k + 1).copied())? {
                continue;
            }
            if self.two64
                && let Some(words) = self.two_param(line, p)?
            {
                params.extend(words);
                continue;
            }
            let (w, op) = self.typed_val(line, p)?;
            let Operand::Local(n) = op else {
                return Err(self.syntax(line, "expected a named parameter"));
            };
            params.push((n, w));
        }
        Ok(params)
    }

    /// A terminator of block `b` (with the result widths of a return), or
    /// `None` for any other instruction.
    fn term(&self, line: usize, s: &str, b: &Open) -> Result<Option<Ended>, Error> {
        let (op, rest) = s.split_once(' ').unwrap_or((s, ""));
        let label = |p: &str| {
            p.strip_prefix("label %")
                .map(|l| l.trim_matches('"').to_string())
                .ok_or_else(|| self.syntax(line, "expected `label %name`"))
        };
        if op == "ret" {
            let (t, ws) = self.ret(line, rest, b)?;
            return Ok(Some((t, Some(ws))));
        }
        Ok(Some((
            match op {
                "br" => match parts(rest).as_slice() {
                    [l] => Term::Br(label(l)?),
                    [c, t, f] => {
                        let (w, c) = self.typed(line, c)?;
                        if w != 1 {
                            return Err(self.syntax(line, "a branch condition is not `i1`"));
                        }
                        Term::CondBr(c, label(t)?, label(f)?)
                    }
                    _ => return Err(self.syntax(line, "malformed `br`")),
                },
                "switch" | "indirectbr" | "invoke" | "resume" | "unreachable" | "callbr" => {
                    return Err(self.unsupported(line, format!("instruction `{op}`")));
                }
                _ => return Ok(None),
            },
            None,
        )))
    }
}

/// The flags an instruction may carry before its type; they only add
/// poison cases, so the lifter ignores them.
pub(crate) const FLAGS: &[&str] = &["nuw", "nsw", "exact", "disjoint", "nneg", "samesign"];
