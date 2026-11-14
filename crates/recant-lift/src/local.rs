//! Local arrays (`alloca`) and constant-length copies (`llvm.memcpy`),
//! #503. Before the reader reads a function, this pass rewrites its lines:
//!
//! - **A copy** is `call void @llvm.memcpy.p0.p0.i64(ptr %d, ptr %s, i64
//!   L, i1 false)` (`.i32` and `i32 L` on RV32IM: the target's index type,
//!   #511) with `L` a constant multiple of 4: `L / 4` moves of a
//!   32-bit word, word `k` at byte `4 k` of both sides, in order. A side
//!   that is a local array (below) reads or sets its word; any other side
//!   is the lines `%"memcpy.<line>.<k>.src" = getelementptr inbounds nuw
//!   i8, ptr %s, i64 4k` and `%"memcpy.<line>.<k>" = load i32, ptr ...` (or
//!   `...dst` and a `store i32`), which the reader then reads under its own
//!   rules (an array, a constant global, the return slot), on the copy's
//!   line.
//! - **A local array** is `%a = alloca [N x i8], align A` whose every use
//!   is a `getelementptr [inbounds] [nuw] i8, ptr %q, i64 K` (`K` a
//!   constant, `%q` the array or such a pointer, inside the `N` bytes), a
//!   `llvm.lifetime.start.p0`/`end.p0` of the array itself, or a side of a
//!   copy at a multiple of 4 bytes, all in one block: rustc's buffer that
//!   copies fill and empty (`chacha20::initial_state`). No caller sees it
//!   (it is the function's own memory), so it is placed nowhere: its lines
//!   are dropped, and in its one block, where the lines run in order, a
//!   copy out of it moves the words the copies into it set. Its words start
//!   unset, as LLVM's do (`undef` until stored), and a lifetime marker
//!   unsets them again: a copy of an unset word is refused, so no claim
//!   reads one and the certificates waive nothing for it. A `load` or a
//!   `store` through it is refused (no real program has one yet).
//!
//! A function with an `alloca` this pass does not take is not rewritten
//! at all: the reader refuses its `alloca` line, with this pass's reason.
//! A copy it cannot read stays a call, which the reader refuses, with the
//! reason. recant-smt reads the same form apart (`llvm_alloca`).

use crate::parse::{group, parts};
use crate::target::Target;
use std::collections::{HashMap, HashSet};

/// The function's lines as the reader reads them.
pub(crate) struct Rewritten {
    /// Each line: its number in the IR text (1-based) and its text.
    pub(crate) lines: Vec<(usize, String)>,
    /// Why a line was left as it was (an `alloca` or a copy).
    pub(crate) why: HashMap<usize, String>,
    /// The line the gate refuses and why (`crate::gate`): the reader
    /// refuses the function there, before it reads a line.
    pub(crate) refused: Option<(usize, String)>,
}

impl Rewritten {
    /// `e`, refused at `line`, with the reason this pass left that line.
    pub(crate) fn explain(&self, line: usize, e: crate::Error) -> crate::Error {
        match (e, self.why.get(&line)) {
            (
                crate::Error::Unsupported {
                    func,
                    line,
                    construct,
                },
                Some(why),
            ) => crate::Error::Unsupported {
                func,
                line,
                construct: format!("{construct} ({why})"),
            },
            (e, _) => e,
        }
    }
}

/// A local array: its bytes, its block, its words set so far (byte
/// offset to the moved word's operand).
struct Local {
    name: String,
    line: usize,
    bytes: u32,
    block: Option<String>,
    words: HashMap<u32, String>,
}

/// The rewriting of one function, line by line.
struct Pass {
    locals: Vec<Local>,
    /// Each pointer into a local: the local and the byte offset.
    ptrs: HashMap<String, (usize, u32)>,
    /// The names the function defines.
    defined: HashSet<String>,
    /// The bytes the function's copies have moved so far.
    copied: u32,
    block: String,
    out: Vec<(usize, String)>,
    why: HashMap<usize, String>,
    /// The module's target: its copy intrinsic and index type (#511).
    target: Target,
}

/// The `%` names of every line of the function (`def` its `define` line)
/// and its block labels, by LLVM's rule for quotes (`crate::line::names`):
/// the set no name a copy writes may take. `Err` with the first reason a
/// line gives (#503's third re-check): a quoted string that is no name, or
/// a name written with an escape (`%"a\2Eb"` is `%a.b`), either of which
/// could hide a name from a scan. A line whose tail the reader refuses
/// (`crate::line::text`) reads as no text: the reader refuses it.
fn function_names(def: &str, body: &[&str]) -> Result<HashSet<String>, String> {
    let mut out = HashSet::new();
    for raw in std::iter::once(def).chain(body.iter().copied()) {
        let text = crate::line::text(raw).unwrap_or_default();
        for (sigil, n) in crate::line::names(text)? {
            if n.contains('\\') {
                let why = format!("a name with an escape (`{sigil}\"{n}\"`)");
                return Err(format!("{why} beside a local array or a copy"));
            }
            if sigil == '%' {
                out.insert(n);
            }
        }
        out.extend(label(raw));
    }
    Ok(out)
}

/// The name of block label line `raw` (no indent, `name:`), if it is one.
fn label(raw: &str) -> Option<String> {
    let text = crate::line::text(raw).unwrap_or_default();
    if raw.starts_with(char::is_whitespace) {
        return None;
    }
    text.strip_suffix(':')
        .map(|l| l.trim_matches('"').to_string())
}

/// The most bytes one copy moves (16,384 words), and the most all the
/// copies of one function move together; a copy past either is refused
/// before it is expanded.
pub(crate) const MAX_COPY: u32 = 65_536;

/// Rewrite `body`, the lines after the `define` line `def` (the first at
/// line `first`, 1-based), up to its `}`.
pub(crate) fn rewrite(def: &str, body: &[&str], first: usize, target: Target) -> Rewritten {
    let same = || Rewritten {
        lines: body
            .iter()
            .enumerate()
            .map(|(k, l)| (first + k, l.to_string()))
            .collect(),
        why: HashMap::new(),
        refused: None,
    };
    if !body
        .iter()
        .any(|l| l.contains(" alloca ") || l.contains("@llvm.memcpy."))
    {
        return same();
    }
    // #503's narrower shapes (`crate::gate_touched`), after the gate of
    // every function (`crate::gate`, #509): every line of the function (the
    // `define` line is `first - 1`), after the comment cut and the tail
    // parser, is one of them to its end; else the reader refuses the
    // function at that line
    let numbered = std::iter::once((first - 1, def)).chain((first..).zip(body.iter().copied()));
    for (n, raw) in numbered {
        let narrow = |t: &str| {
            let (p, toks) = crate::gate::gate(t, target)?;
            match crate::gate_touched::touched(p, &toks, target) {
                true => Ok(()),
                false => Err(crate::gate::no_shape(t, &toks, target)),
            }
        };
        if let Err(e) = crate::line::text(raw).and_then(narrow) {
            let mut r = same();
            r.refused = Some((n, e));
            return r;
        }
    }
    // every name of the function, read by LLVM's rule (or the reason not):
    // a second line of defence behind the gate
    let defined = match function_names(def, body) {
        Ok(names) => names,
        Err(why) => {
            let mut r = same();
            let marked = body.iter().enumerate();
            for (k, _) in
                marked.filter(|(_, l)| l.contains(" alloca ") || l.contains("@llvm.memcpy."))
            {
                r.why.insert(first + k, why.clone());
            }
            return r;
        }
    };
    let mut p = Pass {
        locals: Vec::new(),
        ptrs: HashMap::new(),
        // a copy's names are none of the function's (`function_names`)
        defined,
        copied: 0,
        block: String::new(),
        out: Vec::new(),
        why: HashMap::new(),
        target,
    };
    for (k, raw) in body.iter().enumerate() {
        if let Err((local, why)) = p.line(first + k, raw) {
            let mut r = same();
            // the reader refuses the first `alloca`: each one names the reason
            let why = match local {
                Some(l) => format!("a local array `%{}`: {why}", p.locals[l].name),
                None => why,
            };
            for l in p.locals.iter().map(|l| l.line).chain([first + k]) {
                r.why.insert(l, why.clone());
            }
            return r;
        }
    }
    Rewritten {
        lines: p.out,
        why: p.why,
        refused: None,
    }
}

/// A refusal of a local (when it is one) and why.
type Fail = (Option<usize>, String);

impl Pass {
    /// The local and offset of pointer operand `t` (`ptr ... %q`).
    fn at(&self, t: &str) -> Option<(usize, u32)> {
        match crate::line::operand(t)? {
            ('%', q) => self.ptrs.get(&q).copied(),
            _ => None,
        }
    }

    /// Local `l` is touched on this line: in its one block.
    fn here(&mut self, l: usize) -> Result<(), Fail> {
        let b = self.block.clone();
        match self.locals[l].block.get_or_insert_with(|| b.clone()) {
            had if *had == b => Ok(()),
            had => Err((
                Some(l),
                format!("accessed in two blocks (`%{had}` and `%{b}`)"),
            )),
        }
    }

    /// The byte of word `k` of a copy's side at byte `off` of local `l`.
    fn byte(&self, l: usize, off: u32, k: u32) -> Result<u32, Fail> {
        let at = k.checked_mul(4).and_then(|d| off.checked_add(d));
        at.ok_or((Some(l), format!("a copy's word {k} past 2^32 bytes")))
    }

    /// A copy's word at `(l, off)`: in its block, aligned, inside.
    fn word(&mut self, (l, off): (usize, u32)) -> Result<(), Fail> {
        self.here(l)?;
        let bytes = self.locals[l].bytes;
        if !off.is_multiple_of(4) || off.checked_add(4).is_none_or(|end| end > bytes) {
            return Err((Some(l), format!("a copy's word at byte {off} of {bytes}")));
        }
        Ok(())
    }

    fn line(&mut self, n: usize, raw: &str) -> Result<(), Fail> {
        // a line whose tail the reader refuses (`crate::line`) reads as no
        // text here: it passes through as it is, and the reader refuses it
        let text = crate::line::text(raw).unwrap_or_default().trim();
        if !raw.starts_with(char::is_whitespace) {
            if let Some(label) = text.strip_suffix(':') {
                self.block = label.trim_matches('"').to_string();
            }
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        let (name, rhs) = match crate::line::assignment(text) {
            Some((v, r)) => (Some(v), r),
            None => (None, text),
        };
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        let ps = parts(rest);
        match (op, name) {
            ("alloca", Some(v)) => {
                let bytes = ps
                    .first()
                    .and_then(|t| t.strip_prefix('['))
                    .and_then(|t| t.strip_suffix(" x i8]"));
                match (ps.len(), bytes.and_then(|b| b.trim().parse::<u32>().ok())) {
                    (2, Some(bytes)) if ps[1].starts_with("align ") => {
                        self.ptrs.insert(v.clone(), (self.locals.len(), 0));
                        let local = Local {
                            name: v,
                            line: n,
                            bytes,
                            block: None,
                            words: HashMap::new(),
                        };
                        self.locals.push(local);
                        Ok(())
                    }
                    _ => Err((None, format!("`%{v} = {rhs}` is no local array of bytes"))),
                }
            }
            ("getelementptr", Some(v)) if ps.get(1).and_then(|b| self.at(b)).is_some() => {
                let (l, off) = self.at(ps[1]).unwrap_or_default();
                self.here(l)?;
                let ty = ps[0].split_whitespace().last().unwrap_or_default();
                let k = ps
                    .get(2)
                    .and_then(|k| self.target.after_index(k))
                    .and_then(|k| k.trim().parse::<u32>().ok());
                match (ty, k, ps.len()) {
                    ("i8", Some(k), 3)
                        if off
                            .checked_add(k)
                            .is_some_and(|e| e <= self.locals[l].bytes) =>
                    {
                        self.ptrs.insert(v, (l, off + k));
                        Ok(())
                    }
                    _ => Err((
                        Some(l),
                        format!("a pointer `%{v}` at a run-time or outside offset"),
                    )),
                }
            }
            _ => self.call(n, raw, rhs),
        }
    }

    /// A lifetime marker or a copy, or any other line (a use of a local
    /// there refuses it).
    fn call(&mut self, n: usize, raw: &str, rhs: &str) -> Result<(), Fail> {
        let rhs = rhs.strip_prefix("tail ").unwrap_or(rhs);
        let callee = rhs
            .split_once('@')
            .map(|(_, c)| c.split('(').next().unwrap_or_default());
        let args = rhs
            .find('(')
            .and_then(|o| group(rhs, o))
            .map(|(a, _)| parts(a))
            .unwrap_or_default();
        // LLVM reads a second instruction on the line: only attribute
        // groups (`#N`) may follow a lifetime marker's or a copy's call
        let end = rhs
            .find('(')
            .and_then(|o| group(rhs, o))
            .map_or(rhs.len(), |(_, e)| e);
        let group_only = |t: &str| {
            t.strip_prefix('#')
                .is_some_and(|g| g.parse::<u32>().is_ok())
        };
        let tail_ok = rhs[end..].split_whitespace().all(group_only);
        let ours = callee.filter(|c| c.starts_with("llvm.lifetime.") || *c == self.target.memcpy());
        if let (Some(c), false) = (ours, tail_ok) {
            let why = format!("text after a call to `@{c}`");
            if let Some((l, _)) = self.named(rhs) {
                return Err((Some(l), why));
            }
            self.why.insert(n, why);
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        if let Some(c) = callee.filter(|c| c.starts_with("llvm.lifetime."))
            && let Some((l, off)) = args.last().and_then(|p| self.at(p))
        {
            self.here(l)?;
            if off != 0 || !matches!(c, "llvm.lifetime.start.p0" | "llvm.lifetime.end.p0") {
                return Err((Some(l), format!("`@{c}` at byte {off}")));
            }
            self.locals[l].words.clear();
            return Ok(());
        }
        if callee == Some(self.target.memcpy()) && rhs.starts_with("call void ") {
            return self.copy(n, raw, &args);
        }
        self.escape(raw)?;
        self.out.push((n, raw.to_string()));
        Ok(())
    }

    /// The first local `text` names (by `crate::line::names`) and its name.
    fn named(&self, text: &str) -> Option<(usize, String)> {
        let names = crate::line::names(text).unwrap_or_default();
        names.into_iter().find_map(|(sigil, x)| {
            self.ptrs
                .get(&x)
                .filter(|_| sigil == '%')
                .map(|at| (at.0, x))
        })
    }

    /// Refuse the line's local, if it names one.
    fn escape(&self, raw: &str) -> Result<(), Fail> {
        let text = crate::line::text(raw).unwrap_or_default().trim();
        match self.named(text) {
            Some((l, x)) => Err((
                Some(l),
                format!(
                    "`%{x}` used by `{}`",
                    text.split_whitespace()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            )),
            None => Ok(()),
        }
    }

    /// A copy `args` (`ptr %d, ptr %s, i64 L, i1 false`) on line `n`.
    fn copy(&mut self, n: usize, raw: &str, args: &[&str]) -> Result<(), Fail> {
        // a side's name, written back quoted (`%"x"`, `@"x"`): the readers
        // take a quoted name as the name
        let ptr = |t: &str| {
            let (sigil, n) = crate::line::operand(t).filter(|_| t.starts_with("ptr "))?;
            Some(format!("{sigil}\"{n}\""))
        };
        let len = args
            .get(2)
            .and_then(|t| self.target.after_index(t))
            .and_then(|t| t.trim().parse::<u32>().ok());
        // the length bound first: each side states `dereferenceable(N)`,
        // `N >= L`, and `L <= MAX_COPY`, before any line is written
        let stated = |t: &str| {
            let (_, r) = t.split_once("dereferenceable(")?;
            r.split_once(')')?.0.parse::<u32>().ok()
        };
        let past =
            |l: u32| l > MAX_COPY || args.iter().take(2).any(|t| stated(t).is_none_or(|b| b < l));
        if let Some(l) = len.filter(|l| past(*l)) {
            let why = format!(
                "a copy of {l} bytes past its sides' `dereferenceable` bytes or {MAX_COPY}"
            );
            let side = args.iter().take(2).find_map(|t| self.at(t));
            if let Some((a, _)) = side {
                return Err((Some(a), why));
            }
            self.escape(raw)?;
            self.why.insert(n, why);
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        // and all the function's copies together, before any line is written
        if let Some(l) = len {
            match self.copied.checked_add(l).filter(|t| *t <= MAX_COPY) {
                Some(t) => self.copied = t,
                None => {
                    let why = format!("copies of more than {MAX_COPY} bytes in all");
                    if let Some((a, _)) = args.iter().take(2).find_map(|t| self.at(t)) {
                        return Err((Some(a), why));
                    }
                    self.escape(raw)?;
                    self.why.insert(n, why);
                    self.out.push((n, raw.to_string()));
                    return Ok(());
                }
            }
        }
        let names = (0..len.unwrap_or(0) / 4).flat_map(|k| {
            [
                format!("memcpy.{n}.{k}"),
                format!("memcpy.{n}.{k}.src"),
                format!("memcpy.{n}.{k}.dst"),
            ]
        });
        let clash = names.clone().find(|x| self.defined.contains(x));
        let (Some(d), Some(s), Some(len), true, None) = (
            args.first().and_then(|t| ptr(t)),
            args.get(1).and_then(|t| ptr(t)),
            len,
            args.len() == 4 && args[3] == "i1 false",
            clash,
        ) else {
            self.escape(raw)?;
            self.why.insert(
                n,
                "a copy of no constant length, volatile, or with a name the function defines"
                    .into(),
            );
            self.out.push((n, raw.to_string()));
            return Ok(());
        };
        let (dl, sl) = (self.at(&d), self.at(&s));
        if let (Some(a), Some(b)) = (dl, sl)
            && a.0 == b.0
        {
            return Err((Some(a.0), "a copy within it".into()));
        }
        if !len.is_multiple_of(4) {
            if let Some((l, _)) = dl.or(sl) {
                return Err((
                    Some(l),
                    format!("a copy of {len} bytes, not whole 32-bit words"),
                ));
            }
            self.why
                .insert(n, format!("a copy of {len} bytes, not whole 32-bit words"));
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        for k in 0..len / 4 {
            let word = match sl {
                Some((l, off)) => {
                    let at = self.byte(l, off, k)?;
                    self.word((l, at))?;
                    let got = self.locals[l].words.get(&at).cloned();
                    got.ok_or((
                        Some(l),
                        format!("a copy of byte {at} before a copy sets it"),
                    ))?
                }
                None => {
                    self.out.push((n, format!("  %\"memcpy.{n}.{k}.src\" = getelementptr inbounds nuw i8, ptr {s}, {} {}", self.target.index(), 4 * k)));
                    self.out.push((
                        n,
                        format!(
                            "  %\"memcpy.{n}.{k}\" = load i32, ptr %\"memcpy.{n}.{k}.src\", align 1"
                        ),
                    ));
                    format!("%\"memcpy.{n}.{k}\"")
                }
            };
            match dl {
                Some((l, off)) => {
                    let at = self.byte(l, off, k)?;
                    self.word((l, at))?;
                    self.locals[l].words.insert(at, word);
                }
                None => {
                    self.out.push((n, format!("  %\"memcpy.{n}.{k}.dst\" = getelementptr inbounds nuw i8, ptr {d}, {} {}", self.target.index(), 4 * k)));
                    self.out.push((
                        n,
                        format!("  store i32 {word}, ptr %\"memcpy.{n}.{k}.dst\", align 1"),
                    ));
                }
            }
        }
        Ok(())
    }
}
