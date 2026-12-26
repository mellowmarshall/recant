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
//!   copy at a multiple of 4 bytes: rustc's buffer that copies fill and
//!   empty (`chacha20::initial_state`). No caller sees it (it is the
//!   function's own memory), so it is placed nowhere: its lines are
//!   dropped, and in each block, where the lines run in order, a copy out
//!   of it moves the words set before it in that block. Its words start
//!   unset, as LLVM's do (`undef` until stored), and a lifetime marker
//!   unsets them again; its pointers, constant offsets from the `alloca`,
//!   hold in every block. A load of a word its block did not set reads the
//!   word through the blocks before it (#1017, `crate::local_region`; #766
//!   refused it): a read of an unset word on any path, and a copy of one,
//!   is refused, so no claim reads one and the certificates waive nothing
//!   for it. An array stored at a run-time index is read as byte cells
//!   (#1017, `crate::local_cells`). A fill, a store and a load of its
//!   words are `crate::local_word`'s (#722, after the trip fold).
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

/// A local array: its bytes, its words set so far in the current block
/// (byte offset to the moved word's operand), and its 64-bit words set so
/// far (#998, `crate::local_word`: byte offset to the stored `i64`).
pub(crate) struct Local {
    pub(crate) name: String,
    line: usize,
    pub(crate) bytes: u32,
    pub(crate) words: HashMap<u32, String>,
    pub(crate) wide: HashMap<u32, String>,
    pub(crate) halves: HashMap<u32, String>,
    /// #1017 (`crate::local_region`): whether a byte nothing in this block
    /// has set or unset holds what it held at the block's entry, and the
    /// byte ranges this block has set or unset.
    pub(crate) inherit: bool,
    pub(crate) touched: Vec<(u32, u32)>,
    /// #1017 (`crate::local_cells`): an array of byte cells, and each set.
    pub(crate) cell: bool,
    pub(crate) cells: HashMap<u32, String>,
}

impl Local {
    /// Every word unset (a lifetime marker): none holds a value from an
    /// earlier block either.
    fn unset(&mut self) {
        self.words.clear();
        self.wide.clear();
        self.halves.clear();
        self.cells.clear();
        self.inherit = false;
    }
}

/// The rewriting of one function, line by line.
pub(crate) struct Pass {
    pub(crate) locals: Vec<Local>,
    /// Each pointer into a local: the local and the byte offset.
    pub(crate) ptrs: HashMap<String, (usize, u32)>,
    /// The names the function defines.
    pub(crate) defined: HashSet<String>,
    /// The bytes the function's copies have moved so far.
    pub(crate) copied: u32,
    pub(crate) out: Vec<(usize, String)>,
    pub(crate) why: HashMap<usize, String>,
    /// The module's target: its copy intrinsic and index type (#511).
    pub(crate) target: Target,
    /// Each load of a local array's word (#722): the operand it reads,
    /// which every later line reads in its place (`crate::local_word`).
    pub(crate) forward: HashMap<String, String>,
    /// Whether #722's rules took a word store or load of a local array, or
    /// met a fill of one (taken or refused: no #503 shape has a fill): else
    /// #503's narrower shapes hold (`rewrite`).
    pub(crate) touched_word: bool,
    /// The blocks met so far and the values read across them (#1017).
    pub(crate) region: crate::local_region::Region,
    /// Each pointer into a byte-cell array at a run-time index: the local,
    /// the index's type and operand (#1017, `crate::local_cells`).
    pub(crate) dyn_ptrs: HashMap<String, (usize, String, String)>,
    /// The arrays read as byte cells (`crate::local_cells::scan`).
    pub(crate) cell_arrays: HashSet<String>,
    pub(crate) arr_by_name: HashMap<String, crate::local_array_scan::ArraySpec>,
    pub(crate) arr_specs: HashMap<usize, crate::local_array_scan::ArraySpec>,
    pub(crate) arr_dyn_ptrs: HashMap<String, crate::local_array::DynPtr>,
    pub(crate) idx_bounds: crate::local_bounds::IndexBounds,
    pub(crate) cur_block: String,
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

/// Rewrite `body`, the numbered lines after the `define` line `def` (the
/// first one line after it), up to its `}`.
pub(crate) fn rewrite(def: &str, body: &[(usize, String)], target: Target) -> Rewritten {
    let same = || Rewritten {
        lines: body.to_vec(),
        why: HashMap::new(),
        refused: None,
    };
    let has_alloca = body.iter().any(|(_, l)| l.contains(" alloca "));
    let has_memcpy = body.iter().any(|(_, l)| l.contains("@llvm.memcpy."));
    if !has_alloca && !has_memcpy {
        return same();
    }
    // every name of the function, read by LLVM's rule (or the reason not):
    // a second line of defence behind the gate
    let texts: Vec<&str> = body.iter().map(|(_, l)| l.as_str()).collect();
    let defined = match function_names(def, &texts) {
        Ok(names) => names,
        Err(why) => {
            let mut r = same();
            // no word was touched: the narrower shapes' refusal first
            if has_alloca && let Some(refused) = narrow(def, body, target) {
                r.refused = Some(refused);
                return r;
            }
            let marked = body.iter();
            for (n, _) in
                marked.filter(|(_, l)| l.contains(" alloca ") || l.contains("@llvm.memcpy."))
            {
                r.why.insert(*n, why.clone());
            }
            return r;
        }
    };
    let cell_arrays = crate::local_cells::scan(body);
    let arr_by_name = crate::local_array_scan::scan(body, &cell_arrays);
    let idx_bounds = if arr_by_name.is_empty() {
        Default::default()
    } else {
        crate::local_bounds::IndexBounds::analyze(def, body)
    };
    let mut p = Pass {
        locals: Vec::new(),
        ptrs: HashMap::new(),
        defined,
        copied: 0,
        out: Vec::new(),
        why: HashMap::new(),
        target,
        forward: HashMap::new(),
        touched_word: false,
        region: crate::local_region::Region::default(),
        dyn_ptrs: HashMap::new(),
        cell_arrays,
        arr_by_name,
        arr_specs: HashMap::new(),
        arr_dyn_ptrs: HashMap::new(),
        idx_bounds,
        cur_block: String::new(),
    };
    let mut failed = None;
    let lines = body.iter().map(|(n, l)| (*n, l.as_str()));
    let end = body.last().map_or(0, |l| l.0);
    for line in lines.map(Some).chain([None]) {
        let (n, step) = match line {
            Some((n, raw)) => (n, p.line(n, raw)),
            None => (end, p.close_region()),
        };
        if let Err((local, why)) = step {
            let mut r = same();
            // the reader refuses the first `alloca`: each one names the reason
            let why = match local {
                Some(l) => format!("a local array `%{}`: {why}", p.locals[l].name),
                None => why,
            };
            for l in p.locals.iter().map(|l| l.line).chain([n]) {
                r.why.insert(l, why.clone());
            }
            failed = Some(r);
            break;
        }
    }
    // #503's narrower shapes (`crate::gate_touched`), after the gate of
    // every function (`crate::gate`, #509), for a function whose local
    // arrays the pass took no word store or load of and met no fill of
    // (decided by the pass itself, #766: #722's arrays keep to `crate::local_word`'s rules):
    // every line of the function, after the comment cut and the tail
    // parser, is one of them to its end; else the reader refuses the
    // function at that line
    if has_alloca
        && !p.touched_word
        && (has_memcpy || failed.is_none())
        && let Some(refused) = narrow(def, body, target)
    {
        let mut r = same();
        r.refused = Some(refused);
        return r;
    }
    failed.unwrap_or_else(|| Rewritten {
        lines: p.region_lines(),
        why: p.why,
        refused: None,
    })
}

/// The first line of the function (`def` and `body`) out of #503's
/// narrower shapes, and why.
fn narrow(def: &str, body: &[(usize, String)], target: Target) -> Option<(usize, String)> {
    let first = body.first().map_or(1, |l| l.0);
    let numbered =
        std::iter::once((first - 1, def)).chain(body.iter().map(|(n, l)| (*n, l.as_str())));
    for (n, raw) in numbered {
        let narrow = |t: &str| {
            let (p, toks) = crate::gate::gate(t, target)?;
            match crate::gate_touched::touched(p, &toks, target) {
                true => Ok(()),
                false => Err(crate::gate::no_shape(t, &toks, target)),
            }
        };
        if let Err(e) = crate::line::text(raw).and_then(narrow) {
            return Some((n, e));
        }
    }
    None
}

/// A refusal of a local (when it is one) and why.
pub(crate) type Fail = (Option<usize>, String);

impl Pass {
    /// The local and offset of pointer operand `t` (`ptr ... %q`).
    pub(crate) fn at(&self, t: &str) -> Option<(usize, u32)> {
        match crate::line::operand(t)? {
            ('%', q) => self.ptrs.get(&q).copied(),
            _ => None,
        }
    }

    fn line(&mut self, n: usize, raw: &str) -> Result<(), Fail> {
        // a line whose tail the reader refuses (`crate::line`) reads as no
        // text here: it passes through as it is, and the reader refuses it
        let text = crate::line::text(raw).unwrap_or_default().trim();
        if !raw.starts_with(char::is_whitespace) {
            if let Some(label) = text.strip_suffix(':') {
                let lbl = label.trim_matches('"');
                self.cur_block = lbl.to_string();
                self.enter_block(lbl, n);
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
            ("alloca", Some(v)) => match crate::local_array_scan::parse_alloca(&ps) {
                Some(layout) => {
                    let idx = self.locals.len();
                    if let Some(&spec) = self.arr_by_name.get(&v) {
                        self.arr_specs.insert(idx, spec);
                    }
                    self.ptrs.insert(v.clone(), (idx, 0));
                    let local = Local {
                        cell: self.cell_arrays.contains(&v),
                        name: v,
                        line: n,
                        bytes: layout.total_bytes,
                        words: HashMap::new(),
                        wide: HashMap::new(),
                        halves: HashMap::new(),
                        inherit: false,
                        touched: Vec::new(),
                        cells: HashMap::new(),
                    };
                    self.locals.push(local);
                    Ok(())
                }
                None => Err((None, format!("`%{v} = {rhs}` is no local array of bytes"))),
            },
            ("getelementptr", Some(v)) if ps.get(1).and_then(|b| self.at(b)).is_some() => {
                self.gep(v, &ps)
            }
            ("load", Some(v)) if ps.get(1).is_some_and(|b| self.arr_dyn_at(b).is_some()) => {
                self.array_load_dyn(n, &v, &ps)
            }
            ("load", Some(v)) if ps.get(1).and_then(|b| self.at(b)).is_some() => {
                match self.load(n, &v, &ps)? {
                    true => Ok(()),
                    false => self.call(n, raw, rhs),
                }
            }
            ("store", None) if ps.get(1).is_some_and(|b| self.arr_dyn_at(b).is_some()) => {
                self.array_store_dyn(n, &ps)
            }
            ("store", None) if ps.get(1).is_some_and(|b| self.dyn_at(b).is_some()) => {
                self.cell_store_at(n, &ps)
            }
            ("store", None) if ps.get(1).and_then(|b| self.at(b)).is_some() => {
                match self.store(&ps)? {
                    true => Ok(()),
                    false => self.call(n, raw, rhs),
                }
            }
            ("br", None) => {
                self.region.branch(rest);
                self.call(n, raw, rhs)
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
        let ours = callee.filter(|c| {
            c.starts_with("llvm.lifetime.")
                || [self.target.memcpy(), self.target.memset()].contains(c)
        });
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
            if off != 0 || !matches!(c, "llvm.lifetime.start.p0" | "llvm.lifetime.end.p0") {
                return Err((Some(l), format!("`@{c}` at byte {off}")));
            }
            self.locals[l].unset();
            return Ok(());
        }
        if callee == Some(self.target.memcpy()) && rhs.starts_with("call void ") {
            return self.copy(n, raw, &args);
        }
        if callee == Some(self.target.memset())
            && let Some(at) = args.first().and_then(|p| self.at(p))
        {
            return self.fill(at, &args);
        }
        self.escape(raw)?;
        self.out.push((n, raw.to_string()));
        Ok(())
    }

    /// The first local `text` names (by `crate::line::names`) and its name.
    fn named(&self, text: &str) -> Option<(usize, String)> {
        let names = crate::line::names(text).unwrap_or_default();
        names.into_iter().find_map(|(sigil, x)| {
            let ptr = self.ptrs.get(&x).map(|at| at.0);
            ptr.or_else(|| self.dyn_ptrs.get(&x).map(|at| at.0))
                .or_else(|| self.arr_dyn_ptrs.get(&x).map(|at| at.local))
                .filter(|_| sigil == '%')
                .map(|at| (at, x))
        })
    }

    /// Refuse the line's local, if it names one.
    pub(crate) fn escape(&self, raw: &str) -> Result<(), Fail> {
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
}
