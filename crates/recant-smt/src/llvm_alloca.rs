//! The checker's reading of local arrays (`alloca`) and constant-length
//! copies (`llvm.memcpy`), #503, written apart from the lifter's
//! (`recant_lift::local`). Trusted code, with the rest of
//! [`crate::llvm_ir`]: it rewrites a function's lines before they are
//! read.
//!
//! **A copy** `call void @llvm.memcpy.p0.p0.i64(ptr %d, ptr %s, i64 L, i1
//! false)`, `L` a constant multiple of 4, moves `L` bytes: read as `L / 4`
//! moves of a 32-bit word at byte `4 k` of each side, in order (the sides
//! do not overlap; a copy within one local array is refused). A local
//! side reads or sets its word; any other side becomes the lines
//! `%"memcpy.<line>.<k>.src" = getelementptr inbounds nuw i8, ptr %s, i64
//! 4k` with `%"memcpy.<line>.<k>" = load i32, ...` (or `...dst` with a
//! `store i32`), which the reading of memory (`crate::llvm_mem`) and of
//! the return slot (`crate::llvm_ret`) then take or refuse under their own
//! rules. A copy refused here stays a call (refused, with the reason).
//!
//! **A local array** (LLVM Language Reference, `alloca`) is memory of the
//! function's own frame: no caller and no other function sees it. This
//! reading takes `%a = alloca [N x i8], align A` when each use of `%a` is a
//! `getelementptr` of `i8` at a constant index from it (or from such a
//! pointer), inside its `N` bytes; `llvm.lifetime.start.p0` or
//! `llvm.lifetime.end.p0` of `%a` itself; or a side of a copy, at a
//! multiple of 4 bytes. In a block the lines run in order, so a copy out
//! of the array moves the words set last before it in that block, and the
//! array's lines are dropped. Memory from `alloca` holds `undef` until it
//! is stored, and a lifetime marker makes it so again; a pointer into the
//! array, a constant offset from the `alloca`, holds in every block. A
//! load of a word its block did not set reads it through the blocks
//! before it (#1017, `crate::llvm_alloca_region`; #766 refused it): a word
//! not set on some path, and a copy of one, is refused, so no `undef` word
//! enters a claim, and nothing is waived for it. An array stored at a
//! run-time index is read as byte cells (#1017,
//! `crate::llvm_alloca_cells`). The array has no data word: the
//! program never reads or writes it. A fill, a store and a load of its
//! words are `crate::llvm_alloca_word`'s (#722, after the trip fold).
//!
//! A function with an `alloca` this reading refuses is not rewritten: its
//! `alloca` lines are refused, each with the reason.

use crate::llvm_names::function_names;
use crate::llvm_tail::{assigned, last_local, names};
use crate::llvm_target::Target;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The lines to read: (line number, text), and the reason a line was
/// left as it was.
pub(crate) type Lines = (Vec<(usize, String)>, BTreeMap<usize, String>);

/// One local array.
#[derive(Default)]
pub(crate) struct Arr {
    pub(crate) name: String,
    at: usize,
    pub(crate) bytes: u32,
    pub(crate) set: BTreeMap<u32, String>,
    /// Its 64-bit words set (#998, `crate::llvm_alloca_word`).
    pub(crate) wide: BTreeMap<u32, String>,
    /// #1017 (`crate::llvm_alloca_region`): whether bytes this block has
    /// neither set nor unset hold their value on its entry, and the byte
    /// ranges it set or unset.
    pub(crate) open: bool,
    pub(crate) hit: Vec<(u32, u32)>,
    /// #1017 (`crate::llvm_alloca_cells`): read as byte cells, each set.
    pub(crate) cell: bool,
    pub(crate) cells: BTreeMap<u32, String>,
}

/// A reason a local array is refused (the array, when the line names one).
pub(crate) struct No(pub(crate) Option<usize>, pub(crate) String);

/// The line as `crate::llvm_ir` reads it (`crate::llvm_tail`). A line
/// whose tail it refuses reads as no text here, so it passes through as it
/// is, never expanded or dropped, and the reading refuses it.
fn clean(raw: &str) -> &str {
    crate::llvm_tail::text(raw).unwrap_or_default().trim()
}

/// A copy moves at most this many bytes (16,384 words), and so do all the
/// copies of one function together: past either, a copy is refused before
/// a line of it is written.
const MOST: u32 = 65_536;

/// The rewriting of a function's `body`: its numbered lines after its
/// `define` line `def`, to its `}` (the first one line after `def`).
pub(crate) fn rewrite(
    def: &str,
    body: &[(usize, String)],
    target: Target,
) -> Result<Lines, String> {
    let keep = || -> Vec<(usize, String)> { body.to_vec() };
    let has_alloca = body.iter().any(|(_, l)| l.contains(" alloca "));
    if !has_alloca && body.iter().all(|(_, l)| !l.contains("@llvm.memcpy.")) {
        return Ok((keep(), BTreeMap::new()));
    }
    // every name of the function by LLVM's rule for quotes (a second line
    // of defence behind the gate): a string that is no name, or a name
    // with an escape, refuses the rewrite
    let texts: Vec<&str> = body.iter().map(|(_, l)| l.as_str()).collect();
    let defs = match function_names(def, &texts) {
        Ok(d) => d,
        Err(why) => {
            // no word was touched: the narrower shapes first
            if has_alloca {
                shapes(def, body, target)?;
            }
            let touched = body
                .iter()
                .filter(|(_, l)| l.contains(" alloca ") || l.contains("@llvm.memcpy."));
            return Ok((keep(), touched.map(|(n, _)| (*n, why.clone())).collect()));
        }
    };
    let mut st = State {
        defs,
        target: Some(target),
        ..State::default()
    };
    st.cell_arrs = crate::llvm_alloca_cells::cell_arrays(body);
    let mut refused = None;
    let last = body.last().map_or(0, |(n, _)| *n);
    let lines = body.iter().map(|(n, l)| (*n, Some(l.as_str())));
    for (n, raw) in lines.chain([(last, None)]) {
        let step = match raw {
            Some(raw) => st.read(n, raw),
            None => st.end_region(),
        };
        if let Err(No(a, why)) = step {
            let why = match a {
                Some(a) => format!("a local array `%{}`: {why}", st.arrs[a].name),
                None => why,
            };
            let at = st.arrs.iter().map(|a| a.at).chain([n]);
            refused = Some((keep(), at.map(|l| (l, why.clone())).collect()));
            break;
        }
    }
    // #503's narrower shapes (`crate::llvm_gate_touched`), after the gate
    // of every function (`crate::llvm_gate`, #509), when the reading took
    // no store or load of a local array's word and met no fill (decided by
    // the reading itself, #766: #722's arrays keep to `crate::llvm_alloca_word`'s
    // rules): each line (the `define` line one before the first) one of
    // them, whole; else the reading refuses the function at that line
    if has_alloca && !st.words_touched {
        shapes(def, body, target)?;
    }
    if let Some(r) = refused {
        return Ok(r);
    }
    let out = st.region_out();
    Ok((out, st.left))
}

/// `Err` at the first line of the function (`def`, then `body`) out of
/// #503's narrower shapes.
fn shapes(def: &str, body: &[(usize, String)], target: Target) -> Result<(), String> {
    let first = body.first().map_or(1, |l| l.0);
    let lines = std::iter::once((first - 1, def)).chain(body.iter().map(|(n, l)| (*n, l.as_str())));
    for (n, raw) in lines {
        let narrow = |line: &str| {
            let (p, toks) = crate::llvm_gate::gate(line, target)?;
            let shape: Vec<&str> = toks.iter().map(|t| t.1.as_str()).collect();
            if crate::llvm_gate_touched::touched(p, &shape.join(" "), target) {
                return Ok(());
            }
            let words: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
            Err(crate::llvm_gate::shapeless(line, &words, target))
        };
        crate::llvm_tail::text(raw)
            .and_then(narrow)
            .map_err(|e| format!("line {n}: {e}"))?;
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) arrs: Vec<Arr>,
    /// Pointer name to (array, byte offset).
    pub(crate) into: HashMap<String, (usize, u32)>,
    pub(crate) defs: HashSet<String>,
    /// The bytes the function's copies moved so far.
    moved: u32,
    pub(crate) out: Vec<(usize, String)>,
    left: BTreeMap<usize, String>,
    /// The module's target: its copy intrinsic and `usize` (#511).
    pub(crate) target: Option<Target>,
    /// Each load of a local array's word (#722) and the operand it reads,
    /// which the later lines read in its place (`crate::llvm_alloca_word`).
    pub(crate) forward: BTreeMap<String, String>,
    /// Whether a store or a load of a local array's word was taken by #722's
    /// rules, or a fill of one met, taken or refused (else #503's shapes
    /// hold).
    pub(crate) words_touched: bool,
    /// The blocks read and the values read across them (#1017).
    pub(crate) region: crate::llvm_alloca_region::Region,
    /// Each pointer at a run-time index of a cell array: the array, the
    /// index's type and value (#1017, `crate::llvm_alloca_cells`).
    pub(crate) into_cells: HashMap<String, (usize, String, String)>,
    /// The arrays read as byte cells.
    pub(crate) cell_arrs: HashSet<String>,
}

impl State {
    pub(crate) fn ptr(&self, operand: &str) -> Option<(usize, u32)> {
        self.into.get(&last_local(operand)?).copied()
    }

    /// A copy's word at byte `off` of array `a`.
    fn at(&mut self, a: usize, off: u32) -> Result<(), No> {
        let bytes = self.arrs[a].bytes;
        if !off.is_multiple_of(4) || off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(No(
                Some(a),
                format!("a copy's word at byte {off} of {bytes}"),
            ));
        }
        Ok(())
    }

    fn read(&mut self, n: usize, raw: &str) -> Result<(), No> {
        let text = clean(raw);
        if !raw.starts_with(char::is_whitespace) {
            if let Some(label) = text.strip_suffix(':') {
                // another block: a word set in a block before it is read
                // through its predecessors (`crate::llvm_alloca_region`)
                self.begin_block(label.trim_matches('"'), n);
            }
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        let (def, rhs) = match assigned(text) {
            Some((d, r)) => (Some(d), r),
            None => (None, text),
        };
        let (op, tail) = rhs.split_once(' ').unwrap_or((rhs, ""));
        let args = crate::llvm_ir::split_top(tail);
        if let (Some(d), "alloca") = (&def, op) {
            let n_bytes = args
                .first()
                .and_then(|t| t.strip_prefix('['))
                .and_then(|t| t.strip_suffix(" x i8]"))
                .and_then(|t| t.trim().parse::<u32>().ok());
            let aligned = args.get(1).is_some_and(|t| t.starts_with("align "));
            let (Some(bytes), 2, true) = (n_bytes, args.len(), aligned) else {
                return Err(No(
                    None,
                    format!("`%{d} = {rhs}` is no local array of bytes"),
                ));
            };
            self.into.insert(d.clone(), (self.arrs.len(), 0));
            self.arrs.push(Arr {
                name: d.clone(),
                at: n,
                bytes,
                cell: self.cell_arrs.contains(d),
                ..Arr::default()
            });
            return Ok(());
        }
        let through = args.get(1).and_then(|p| self.ptr(p));
        let at_run_time = args.get(1).and_then(|p| self.cell_ptr(p));
        match (op, &def, through) {
            ("store", None, None) if at_run_time.is_some() => self.cell_store_at(n, &args),
            ("br", None, _) => {
                self.region.br(tail);
                self.other(n, raw, rhs)
            }
            ("getelementptr", Some(d), Some(at)) => self.gep(d, at, &args),
            ("load", Some(d), Some(at)) if self.load(n, d, at, &args)? => Ok(()),
            ("store", None, Some(at)) if self.store(at, &args)? => Ok(()),
            _ => self.other(n, raw, rhs),
        }
    }

    /// No array of this line's (`Err` when it names one).
    fn none(&self, raw: &str) -> Result<(), No> {
        let text = clean(raw);
        let locals = names(text).unwrap_or_default().into_iter();
        for x in locals.filter(|(sigil, _)| *sigil == '%').map(|(_, x)| x) {
            let arr = self.into.get(&x).map(|p| p.0);
            if let Some(a) = arr.or_else(|| self.into_cells.get(&x).map(|p| p.0)) {
                let head: Vec<&str> = text.split_whitespace().take(3).collect();
                return Err(No(Some(a), format!("`%{x}` used by `{}`", head.join(" "))));
            }
        }
        Ok(())
    }

    fn other(&mut self, n: usize, raw: &str, rhs: &str) -> Result<(), No> {
        let call = rhs.trim_start_matches("tail ");
        let callee = call
            .split('@')
            .nth(1)
            .and_then(|c| c.split('(').next())
            .unwrap_or_default();
        let open = call.find('(');
        let group = open.and_then(|o| crate::llvm_ir::parens(call, o).ok());
        let inner = group.map(crate::llvm_ir::split_top).unwrap_or_default();
        // a second instruction may follow on the line in LLVM: after a
        // lifetime marker's or a copy's call, only attribute groups `#N`
        let after = open
            .zip(group)
            .map_or("", |(o, g)| &call[o + g.len() + 2..]);
        let attrs = after.split_whitespace().all(|t| {
            t.len() > 1 && t.starts_with('#') && t[1..].bytes().all(|c| c.is_ascii_digit())
        });
        let copy = self.target.map(Target::memcpy);
        let fill = self.target.map(Target::memset);
        let mine =
            callee.starts_with("llvm.lifetime.") || Some(callee) == copy || Some(callee) == fill;
        if mine && !attrs {
            let why = format!("text after a call to `@{callee}`");
            let locals = names(call).unwrap_or_default().into_iter();
            if let Some(&(a, _)) = locals
                .filter(|(c, _)| *c == '%')
                .find_map(|(_, x)| self.into.get(&x))
            {
                return Err(No(Some(a), why));
            }
            self.left.insert(n, why);
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        if callee.starts_with("llvm.lifetime.") {
            let target = inner.last().and_then(|p| last_local(p));
            if let Some((a, off)) = target.and_then(|p| self.into.get(&p).copied()) {
                if off != 0
                    || (callee != "llvm.lifetime.start.p0" && callee != "llvm.lifetime.end.p0")
                {
                    return Err(No(Some(a), format!("`@{callee}` at byte {off}")));
                }
                self.arrs[a].forget();
                return Ok(());
            }
        }
        if Some(callee) == copy && call.starts_with("call void ") {
            return self.memcpy(n, raw, &inner);
        }
        if let (true, Some(at)) = (
            Some(callee) == fill,
            inner.first().and_then(|p| self.ptr(p)),
        ) {
            return self.memset(at, &inner);
        }
        self.none(raw)?;
        self.out.push((n, raw.to_string()));
        Ok(())
    }

    fn memcpy(&mut self, n: usize, raw: &str, args: &[&str]) -> Result<(), No> {
        let ix = self.target.map(Target::usize_type).unwrap_or_default();
        let side = |k: usize| {
            let t = args.get(k)?;
            // the side's name, written back quoted: a reading takes `%"x"` as `x`
            let (sigil, n) = names(t).ok()?.pop().filter(|_| t.starts_with("ptr "))?;
            Some(format!("{sigil}\"{n}\""))
        };
        let len = args
            .get(2)
            .and_then(|t| self.target?.sized(t)?.trim().parse::<u32>().ok());
        // bounded before any line is written: each side states at least
        // `L` bytes (`dereferenceable`), and `L` is at most `MOST`
        let states = |t: &&str| -> Option<u32> {
            let at = t.find("dereferenceable(")? + "dereferenceable(".len();
            t[at..].split(')').next()?.parse().ok()
        };
        if let Some(l) = len {
            let short = args.iter().take(2).any(|t| states(t).is_none_or(|b| b < l));
            if l > MOST || short {
                let why = format!(
                    "a copy of {l} bytes past its sides' `dereferenceable` bytes or {MOST}"
                );
                if let Some((a, _)) = args.iter().take(2).find_map(|t| self.ptr(t)) {
                    return Err(No(Some(a), why));
                }
                self.none(raw)?;
                self.left.insert(n, why);
                self.out.push((n, raw.to_string()));
                return Ok(());
            }
        }
        if let Some(l) = len {
            let all = self.moved.checked_add(l).filter(|m| *m <= MOST);
            let Some(m) = all else {
                let why = format!("copies of more than {MOST} bytes in all");
                if let Some((a, _)) = args.iter().take(2).find_map(|t| self.ptr(t)) {
                    return Err(No(Some(a), why));
                }
                self.none(raw)?;
                self.left.insert(n, why);
                self.out.push((n, raw.to_string()));
                return Ok(());
            };
            self.moved = m;
        }
        let made = |k: u32| {
            [
                format!("memcpy.{n}.{k}"),
                format!("memcpy.{n}.{k}.src"),
                format!("memcpy.{n}.{k}.dst"),
            ]
        };
        let clash = (0..len.unwrap_or(0) / 4)
            .flat_map(made)
            .any(|x| self.defs.contains(&x));
        let ok = args.len() == 4 && args.get(3) == Some(&"i1 false") && !clash;
        let (Some(dst), Some(src), Some(len), true) = (side(0), side(1), len, ok) else {
            self.none(raw)?;
            let why = "a copy of no constant length, volatile, or with a name the function defines";
            self.left.insert(n, why.to_string());
            self.out.push((n, raw.to_string()));
            return Ok(());
        };
        let (d, s) = (self.ptr(&dst), self.ptr(&src));
        if let (Some((a, _)), Some((b, _))) = (d, s)
            && a == b
        {
            return Err(No(Some(a), "a copy within it".to_string()));
        }
        if dst == src && len > 0 {
            self.left
                .insert(n, "a copy between identical pointers".to_string());
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        if !len.is_multiple_of(4) {
            let why = format!("a copy of {len} bytes, not whole 32-bit words");
            if let Some((a, _)) = d.or(s) {
                return Err(No(Some(a), why));
            }
            self.left.insert(n, why);
            self.out.push((n, raw.to_string()));
            return Ok(());
        }
        let mut k = 0;
        while k < len / 4 {
            if self.memcpy_wide(n, (s, d), (k, len / 4), (&dst, ix))? {
                k += 2;
                continue;
            }
            let v = if let Some((a, off)) = s {
                let b = word_at(a, off, k)?;
                self.at(a, b)?;
                let got = self.arrs[a].set.get(&b).cloned();
                got.ok_or(No(
                    Some(a),
                    format!("a copy of byte {b} before a copy sets it"),
                ))?
            } else {
                let g = format!("%\"memcpy.{n}.{k}.src\"");
                self.out.push((
                    n,
                    format!(
                        "  {g} = getelementptr inbounds nuw i8, ptr {src}, {ix} {}",
                        4 * k
                    ),
                ));
                self.out.push((
                    n,
                    format!("  %\"memcpy.{n}.{k}\" = load i32, ptr {g}, align 1"),
                ));
                format!("%\"memcpy.{n}.{k}\"")
            };
            if let Some((a, off)) = d {
                let b = word_at(a, off, k)?;
                self.at(a, b)?;
                self.put(a, b, 4, v);
            } else {
                let g = format!("%\"memcpy.{n}.{k}.dst\"");
                self.out.push((
                    n,
                    format!(
                        "  {g} = getelementptr inbounds nuw i8, ptr {dst}, {ix} {}",
                        4 * k
                    ),
                ));
                self.out
                    .push((n, format!("  store i32 {v}, ptr {g}, align 1")));
            }
            k += 1;
        }
        Ok(())
    }
}

/// The byte of a copy's word `k` from byte `off` of array `a`.
fn word_at(a: usize, off: u32, k: u32) -> Result<u32, No> {
    (4 * k)
        .checked_add(off)
        .ok_or(No(Some(a), format!("a copy's word {k} past 2^32 bytes")))
}
