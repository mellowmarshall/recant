//! The reader for the LLVM IR text rustc writes (`--emit=llvm-ir`): it
//! finds one `define` and reads its blocks into [`crate::llvm`]. Only the
//! subset there is read; any other instruction, type, call or operand is an
//! [`Error::Unsupported`] that names it.

use crate::error::Error;
use crate::llvm::{Bin, Block, Function, Inst, Intrinsic, Op, Operand, Phi, Pred, Term};

/// The symbol of `define` line `l` when it is the function `name`: the
/// symbol `@name` itself, or for a Rust path `a::b` the legacy mangling
/// `_ZN1a1b17h<16 hex>E` or the v0 mangling `_RNvCs<disambiguator>_1a1b`
/// (`_RNvNtCs<disambiguator>_1a1m1b` for `a::m::b`, one `Nt` per module).
fn symbol<'l>(l: &'l str, name: &str) -> Option<&'l str> {
    let at = l.find(" @")? + 2;
    let raw = &l[at..at + l[at..].find('(')?];
    let sym = raw.trim_matches('"');
    if sym == name {
        return Some(raw);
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
    (legacy || v0).then_some(raw)
}

/// Read function `name` of the IR text `ir`: a symbol, or a Rust path
/// (see [`symbol`]).
pub fn function(ir: &str, name: &str) -> Result<Function, Error> {
    let lines: Vec<&str> = ir.lines().collect();
    let (start, sym) = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("define "))
        .find_map(|(i, l)| symbol(l, name).map(|s| (i, s)))
        .ok_or_else(|| Error::NoFunction(name.to_string()))?;
    let r = Reader {
        func: name.to_string(),
        sym: sym.to_string(),
    };
    let mut blocks: Vec<Block> = Vec::new();
    let mut open: Option<Open> = None;
    let mut instructions = 0;
    let mut end = None;
    for (k, raw) in lines.iter().enumerate().skip(start + 1) {
        let line = k + 1;
        let text = raw.split(';').next().unwrap_or_default().trim_end();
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
        let text = strip_metadata(text.trim());
        if let Some(term) = r.term(line, text)? {
            let b = open.take().unwrap_or_else(|| Open::new(""));
            blocks.push(Block {
                label: b.label,
                phis: b.phis,
                insts: b.insts,
                term,
                term_line: line,
            });
        } else {
            r.inst(line, text, b)?;
        }
    }
    let end = end.ok_or_else(|| r.syntax(start + 1, "the function has no closing `}`"))?;
    if open.is_some() {
        return Err(r.syntax(end, "a block ends without a terminator"));
    }
    let (params, ret_width) = r.signature(start + 1, lines[start])?;
    Ok(Function {
        name: name.to_string(),
        params,
        ret_width,
        blocks,
        instructions,
    })
}

/// The label LLVM gives an entry block written without one: the next
/// number after the unnamed parameters (`%0`, `%1`, ...).
fn implicit_entry(def: &str, sym: &str) -> String {
    let args = def
        .find(&format!("@{sym}("))
        .and_then(|i| group(def, i + sym.len() + 1))
        .map_or("", |(a, _)| a);
    let unnamed = parts(args)
        .iter()
        .filter(|p| {
            last_two(p)
                .1
                .and_then(|t| t.strip_prefix('%'))
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .count();
    unnamed.to_string()
}

/// A block being read.
struct Open {
    label: String,
    phis: Vec<Phi>,
    insts: Vec<Inst>,
}

impl Open {
    fn new(label: &str) -> Self {
        Open {
            label: label.trim_matches('"').to_string(),
            phis: Vec::new(),
            insts: Vec::new(),
        }
    }
}

/// `s` without its trailing metadata attachments (`, !dbg !12`): the text
/// before the first comma outside brackets that `!` follows.
fn strip_metadata(s: &str) -> &str {
    let mut depth = 0i32;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            ',' if depth == 0 && s[i + 1..].trim_start().starts_with('!') => return s[..i].trim(),
            _ => {}
        }
    }
    s
}

/// The parts of `s` between commas outside brackets and parentheses.
fn parts(s: &str) -> Vec<&str> {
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
fn group(s: &str, open: usize) -> Option<(&str, usize)> {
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
fn last_two(s: &str) -> (Option<&str>, Option<&str>) {
    let mut t = s.split_whitespace().rev();
    let last = t.next();
    (t.next(), last)
}

struct Reader {
    /// The name the caller gave.
    func: String,
    /// The function's symbol.
    sym: String,
}

impl Reader {
    fn syntax(&self, line: usize, msg: &str) -> Error {
        Error::Syntax {
            func: self.func.clone(),
            line,
            msg: msg.to_string(),
        }
    }

    fn unsupported(&self, line: usize, construct: String) -> Error {
        Error::Unsupported {
            func: self.func.clone(),
            line,
            construct,
        }
    }

    /// The width of an integer type of the subset.
    fn ty(&self, line: usize, t: Option<&str>) -> Result<u32, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected a type"))?;
        match t.strip_prefix('i').and_then(|w| w.parse::<u32>().ok()) {
            Some(w @ (1 | 8 | 16 | 32)) => Ok(w),
            _ => Err(self.unsupported(line, format!("type `{t}`"))),
        }
    }

    /// An operand of width `w`.
    fn operand(&self, line: usize, t: Option<&str>, w: u32) -> Result<Operand, Error> {
        let t = t.ok_or_else(|| self.syntax(line, "expected an operand"))?;
        if let Some(n) = t.strip_prefix('%') {
            return Ok(Operand::Local(n.trim_matches('"').to_string()));
        }
        let mask = crate::ops::mask(w);
        match t {
            "true" => Ok(Operand::Const(1)),
            "false" => Ok(Operand::Const(0)),
            "poison" | "undef" => Ok(Operand::Undef),
            _ => match t.parse::<i64>() {
                // two's complement, cut to the width
                Ok(v) => Ok(Operand::Const(v as u32 & mask)),
                Err(_) => Err(self.unsupported(line, format!("operand `{t}`"))),
            },
        }
    }

    /// A typed operand `ty [attrs] op`: its width and operand.
    fn typed(&self, line: usize, s: &str) -> Result<(u32, Operand), Error> {
        let first = s.split_whitespace().find(|t| !FLAGS.contains(t));
        let w = self.ty(line, first)?;
        let (_, last) = last_two(s);
        Ok((w, self.operand(line, last, w)?))
    }

    /// The parameters and the result width of a `define` line.
    fn signature(&self, line: usize, def: &str) -> Result<(Vec<(String, u32)>, u32), Error> {
        let at = def
            .find(&format!("@{}(", self.sym))
            .ok_or_else(|| self.syntax(line, "expected `@name(`"))?;
        let (_, ret) = last_two(&def[..at]);
        let ret_width = self.ty(line, ret)?;
        let open = at + self.sym.len() + 1;
        let (args, _) = group(def, open).ok_or_else(|| self.syntax(line, "unclosed `(`"))?;
        let mut params = Vec::new();
        for p in parts(args).into_iter().filter(|p| !p.is_empty()) {
            let (w, op) = self.typed(line, p)?;
            let Operand::Local(n) = op else {
                return Err(self.syntax(line, "expected a named parameter"));
            };
            params.push((n, w));
        }
        Ok((params, ret_width))
    }

    /// A terminator, or `None` for any other instruction.
    fn term(&self, line: usize, s: &str) -> Result<Option<Term>, Error> {
        let (op, rest) = s.split_once(' ').unwrap_or((s, ""));
        let label = |p: &str| {
            p.strip_prefix("label %")
                .map(|l| l.trim_matches('"').to_string())
                .ok_or_else(|| self.syntax(line, "expected `label %name`"))
        };
        Ok(Some(match op {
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
            "ret" => Term::Ret(self.typed(line, rest)?.1),
            "switch" | "indirectbr" | "invoke" | "resume" | "unreachable" | "callbr" => {
                return Err(self.unsupported(line, format!("instruction `{op}`")));
            }
            _ => return Ok(None),
        }))
    }

    /// A value-defining instruction (or a dropped hint), added to `b`.
    fn inst(&self, line: usize, s: &str, b: &mut Open) -> Result<(), Error> {
        let (name, rhs) = match s.split_once(" = ") {
            Some((n, r)) if n.starts_with('%') => (n[1..].trim_matches('"').to_string(), r.trim()),
            _ => (String::new(), s),
        };
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        if op == "phi" {
            return self.phi(line, name, rest, b);
        }
        if op == "call" || op.ends_with("tail") {
            return self.call(line, name, rhs, b);
        }
        let (width, arg_width, op) = match op {
            "add" | "sub" | "mul" | "xor" | "and" | "or" | "shl" | "lshr" | "ashr" => {
                let [a, c] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected two operands"));
                };
                let (w, x) = self.typed(line, a)?;
                let y = self.operand(line, Some(c), w)?;
                (w, w, Op::Bin(bin(op), x, y))
            }
            "icmp" => {
                let [a, c] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected two operands"));
                };
                let a = a.split_whitespace().filter(|t| !FLAGS.contains(t));
                let (p, t) = (
                    a.clone().next().unwrap_or_default(),
                    a.skip(1).collect::<Vec<_>>().join(" "),
                );
                let p = pred(p).ok_or_else(|| self.syntax(line, "unknown icmp predicate"))?;
                let (w, x) = self.typed(line, &t)?;
                let y = self.operand(line, Some(c), w)?;
                (1, w, Op::Icmp(p, x, y))
            }
            "select" => {
                let [c, x, y] = parts(rest)[..] else {
                    return Err(self.syntax(line, "expected three operands"));
                };
                let (cw, c) = self.typed(line, c)?;
                let (w, x) = self.typed(line, x)?;
                let (_, y) = self.typed(line, y)?;
                if cw != 1 {
                    return Err(self.unsupported(line, "vector `select`".to_string()));
                }
                (w, w, Op::Select(c, x, y))
            }
            "zext" | "sext" | "trunc" => {
                let (from, to) = rest
                    .split_once(" to ")
                    .ok_or_else(|| self.syntax(line, "expected `to`"))?;
                let (fw, x) = self.typed(line, from)?;
                let tw = self.ty(line, Some(to.trim()))?;
                let op = match op {
                    "zext" => Op::Zext(x),
                    "sext" => Op::Sext(x),
                    _ => Op::Trunc(x),
                };
                (tw, fw, op)
            }
            "freeze" => {
                let (w, x) = self.typed(line, rest)?;
                (w, w, Op::Freeze(x))
            }
            _ => return Err(self.unsupported(line, format!("instruction `{op}`"))),
        };
        b.insts.push(Inst {
            name,
            width,
            arg_width,
            op,
            line,
        });
        Ok(())
    }

    fn phi(&self, line: usize, name: String, rest: &str, b: &mut Open) -> Result<(), Error> {
        let open = rest
            .find('[')
            .ok_or_else(|| self.syntax(line, "expected `[`"))?;
        let width = self.ty(line, rest[..open].split_whitespace().last())?;
        let mut incoming = Vec::new();
        for p in parts(&rest[open..]) {
            let inner = p.trim_start_matches('[').trim_end_matches(']');
            let [v, l] = parts(inner)[..] else {
                return Err(self.syntax(line, "malformed phi entry"));
            };
            let l = l
                .strip_prefix('%')
                .ok_or_else(|| self.syntax(line, "expected `%label`"))?;
            incoming.push((
                self.operand(line, Some(v), width)?,
                l.trim_matches('"').to_string(),
            ));
        }
        b.phis.push(Phi {
            name,
            width,
            incoming,
            line,
        });
        Ok(())
    }

    fn call(&self, line: usize, name: String, s: &str, b: &mut Open) -> Result<(), Error> {
        let at = s
            .find('@')
            .ok_or_else(|| self.unsupported(line, "indirect call".to_string()))?;
        let open = s[at..]
            .find('(')
            .map(|i| at + i)
            .ok_or_else(|| self.syntax(line, "expected `(`"))?;
        let callee = &s[at + 1..open];
        let (args, _) = group(s, open).ok_or_else(|| self.syntax(line, "unclosed `(`"))?;
        let (_, ret) = last_two(&s[..at]);
        if callee == "llvm.assume" {
            // a hint: the code is right without it
            return Ok(());
        }
        let refuse = || self.unsupported(line, format!("call to `@{callee}`"));
        let base = callee.rsplit_once('.').map(|(b, _)| b).ok_or_else(refuse)?;
        let f = match base {
            "llvm.fshl" => Intrinsic::Fshl,
            "llvm.fshr" => Intrinsic::Fshr,
            "llvm.umin" => Intrinsic::Umin,
            "llvm.umax" => Intrinsic::Umax,
            "llvm.smin" => Intrinsic::Smin,
            "llvm.smax" => Intrinsic::Smax,
            _ => return Err(refuse()),
        };
        let width = self.ty(line, ret)?;
        let mut ops = Vec::new();
        for a in parts(args) {
            let (w, x) = self.typed(line, a)?;
            if w != width {
                return Err(self.syntax(line, "intrinsic operand of another width"));
            }
            ops.push(x);
        }
        let arity = if matches!(f, Intrinsic::Fshl | Intrinsic::Fshr) {
            3
        } else {
            2
        };
        if ops.len() != arity {
            return Err(self.syntax(line, "wrong number of intrinsic operands"));
        }
        b.insts.push(Inst {
            name,
            width,
            arg_width: width,
            op: Op::Intrinsic(f, ops),
            line,
        });
        Ok(())
    }
}

/// The flags an instruction may carry before its type; they only add
/// poison cases, so the lifter ignores them.
const FLAGS: &[&str] = &["nuw", "nsw", "exact", "disjoint", "nneg", "samesign"];

fn bin(op: &str) -> Bin {
    match op {
        "add" => Bin::Add,
        "sub" => Bin::Sub,
        "mul" => Bin::Mul,
        "xor" => Bin::Xor,
        "and" => Bin::And,
        "or" => Bin::Or,
        "shl" => Bin::Shl,
        "lshr" => Bin::Lshr,
        _ => Bin::Ashr,
    }
}

fn pred(p: &str) -> Option<Pred> {
    Some(match p {
        "eq" => Pred::Eq,
        "ne" => Pred::Ne,
        "ugt" => Pred::Ugt,
        "uge" => Pred::Uge,
        "ult" => Pred::Ult,
        "ule" => Pred::Ule,
        "sgt" => Pred::Sgt,
        "sge" => Pred::Sge,
        "slt" => Pred::Slt,
        "sle" => Pred::Sle,
        _ => return None,
    })
}
