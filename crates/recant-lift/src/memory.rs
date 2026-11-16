//! The lifter's reading of memory (#360, part of #51): fixed-size arrays
//! passed by reference, and the words of them a function loads and
//! stores.
//!
//! **Which pointers.** A parameter `ptr noalias ... dereferenceable(N)
//! %p` (rustc's `&mut [T; n]`, `&[T; n]`, `&mut T`) is an array of `N`
//! bytes that no other pointer reaches: `noalias` says no other access
//! goes through another pointer while the function runs, so its words
//! change only by this function's own stores. Any other pointer parameter
//! (no `noalias`, no `dereferenceable`) is refused by name.
//!
//! **Slices (#466).** A slice parameter (`&[T]`, `&mut [T]`) is rustc's
//! pair `ptr %x.0, i64 %x.1`: a pointer with no `dereferenceable`, then
//! its length in elements. The data memory has a fixed size (`msize`)
//! and each array a fixed base, set when the function is lifted
//! (`crate::wrap`), but the length is a run-time `i64` that the IR bounds
//! only by its `range` (below `2^63` bytes). So no fixed set of data
//! words can hold the slice, and the backend cannot place it. The pair is
//! refused by name (`slice`), with both parameters. A fixed-size array
//! (`&[T; N]`, `&mut [T; N]`) is read as above.
//!
//! **Which accesses.** `load iN` and `store iN` of a word at a constant
//! byte offset into such an array: the parameter itself, or a chain of
//! `getelementptr [inbounds] [nuw] i8, ptr %q, i64 K` from it (rustc's
//! form at `-C opt-level=1`). The bound is proven here, by the lifter,
//! on constants: each access is of one width `w` per array, at an offset
//! that is a multiple of `w / 8`, with `offset + w / 8 <= N`; anything
//! else is refused by name (a run-time index, an access past the array,
//! mixed widths in one array, a misaligned word). The index is then the
//! element `offset / (w / 8)`; it never depends on a run-time value.
//!
//! **What they mean.** Each word is read at most once (two loads of one
//! word are refused), every store is in a block that returns (each such
//! block storing the same words), and no load of a word follows its
//! store. So each load reads the word the caller passed, and each stored
//! word is a result: the function is a scalar function whose inputs are
//! its integer parameters, then the words it touches (in array, then
//! offset order), and whose results are its returned words, then the
//! words it stores (in the same order), as the return slot's stores are
//! results (`crate::parse_ret`). A load's value is the input parameter
//! of its word, named by the load; a word stored but never loaded is the
//! input `<param>@<offset>`, which the function ignores.
//!
//! **The data memory** (`crate::wrap`): the arrays in parameter order,
//! each from its own base word, one data word per word of the array's
//! access width `w` (zero-extended to 32 bits), not per element of its
//! Rust type, with nothing between them; `msize` is the sum of their
//! lengths. An array accessed as `i32` is `N / 4` data words, so the
//! caller, and every function that shares an array, must agree on its
//! width.
//!
//! **Run-time indexes (#361, #368).** A `load iN` through `getelementptr
//! [inbounds] [nuw] T, ptr %q, i64 %k`, `%q` a pointer at a constant byte
//! offset into an array that the function never stores (a read-only
//! parameter, or a constant global table, `crate::table`), `T` a step of
//! `N / 8` bytes (`i8`, `[2 x i8]`, `[4 x i8]`), where `%k` is `zext
//! [nneg] iK %x to i64`. The lifter bounds `%x` on its form alone: below
//! `2^K`, and at most `C` when `%x` is `and %y, C` or at most
//! `(2^K - 1) >> C` when `%x` is `lshr %y, C` (the defining line read
//! before the index); the load is refused by name unless the access is of the
//! array's one width, aligned, and that bound is below the array's words
//! left from the element `k` the pointer steps from. The load is then the
//! instruction [`Op::Load`]: the lifter emits `v ^= m[base + k + x]`
//! (MXOR, the memory unchanged) into a fresh ancilla, and the uncompute
//! half's copy of it clears `v` again. The bound is the lifter's claim;
//! the certificates prove it again on the checker's own reading
//! (recant-smt `llvm_mem`, `lift_load`), and the backend keeps its bounds
//! guard on the access (its rule omits the guard only on a literal
//! address). On a 32-bit target the index type is `i32`, and a `zext` to
//! `i32` whose every use is an index is read the same way
//! (`crate::index_zext`, #545). A `zext` or `sext` to `i64` used any other way, a `sext`, a
//! step that is not the load's width, and a run-time index into an array
//! the function stores at a constant index are refused by name. A store
//! at a run-time index is `crate::store`'s (#387): its array is written,
//! and the rules above hold for the other arrays.
//!
//! **Constant global arrays** (`crate::table`) are arrays too, after the
//! parameters in the order the function first names them, each with its
//! initializer ([`Array::init`]): the data memory must hold it when the
//! program starts (`crate::wrap`), and nothing stores into it.

use crate::error::Error;
use crate::llvm::{Inst, Op, Operand};
use crate::parse::{Reader, last_two, parts};
use std::collections::HashMap;

/// An array passed by reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Array {
    /// The parameter (without the `%`).
    pub param: String,
    /// Its `dereferenceable` bytes.
    pub bytes: u32,
    /// The width of every access (32 when nothing accesses it).
    pub width: u32,
    /// Its first data word.
    pub base: u32,
    /// The words of a constant global table (`crate::table`, the
    /// parameter `@<name>`), which the data memory must hold at the start.
    pub init: Option<Vec<u32>>,
    /// The first data word of its shadow, when the function stores into
    /// it at a run-time index (`crate::store`).
    pub shadow: Option<u32>,
}

impl Array {
    /// Its words: one per word of the access width (not per element of
    /// the Rust type).
    pub fn len(&self) -> u32 {
        self.bytes / (self.width / 8)
    }

    /// Does it hold no word?
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A word the function touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Its array (an index of [`Memory::arrays`]).
    pub array: usize,
    /// Its element.
    pub index: u32,
    /// Its input parameter: the load that reads it, or `<param>@<offset>`.
    pub name: String,
    /// Does the function store it (is it a result word)?
    pub stored: bool,
}

/// The arrays of a function and the words it touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memory {
    /// The arrays, in parameter order.
    pub arrays: Vec<Array>,
    /// The words touched, in array then element order: the input
    /// parameters after the integer ones, in this order; the stored ones
    /// are the result words after the returned ones, in this order.
    pub words: Vec<Word>,
}

impl Memory {
    /// The data memory's size: every array's words, and each shadow's
    /// (`crate::store`).
    pub fn msize(&self) -> u32 {
        let shadows = self.arrays.iter().filter(|a| a.shadow.is_some());
        self.arrays.iter().map(Array::len).sum::<u32>() + shadows.map(Array::len).sum::<u32>()
    }

    /// The first data word that run-time accesses of array `a` reach: its
    /// shadow when the function stores into it at a run-time index
    /// (`crate::store`), else its base.
    pub fn reached(&self, a: usize) -> u32 {
        self.arrays[a].shadow.unwrap_or(self.arrays[a].base)
    }

    /// The data word of `w`.
    pub fn address(&self, w: &Word) -> u32 {
        self.arrays[w.array].base + w.index
    }

    /// The constant global tables: each one's base and words.
    pub fn tables(&self) -> Vec<(u32, &[u32])> {
        self.arrays
            .iter()
            .filter_map(|a| Some((a.base, a.init.as_deref()?)))
            .collect()
    }
}

/// A pointer at a run-time index (#361, #368): `getelementptr` of stride
/// `stride` bytes from byte `off` of an array, at index `x`.
#[derive(Clone, Debug)]
struct Indexed {
    /// The array.
    array: usize,
    /// The byte offset of the pointer it steps from.
    off: u32,
    /// The bytes of one step.
    stride: u32,
    /// The index, before its `zext`.
    x: Operand,
    /// The index's width.
    from: u32,
    /// The lifter's bound of the index.
    max: u32,
}

/// A store of the block being read: array, byte offset, width, word, line.
pub(crate) type Store = (usize, u32, u32, Operand, usize);

/// The memory of a function, and the input parameters of its words.
pub(crate) type Read = (Memory, Vec<(String, u32)>);

/// An array as read: its name, bytes, width (once accessed) and a
/// global's bytes.
type ArrayRead = (String, u32, Option<u32>, Option<Vec<u8>>);

/// The memory reading of a function, as its lines are read.
#[derive(Debug, Default)]
pub(crate) struct Reading<'a> {
    /// The module text (for its constant globals, `crate::table`).
    ir: &'a str,
    /// The function's own lines (its `getelementptr`s).
    body: &'a str,
    /// The arrays, in parameter order, then the globals (widths set by
    /// the first access; a global's bytes).
    arrays: Vec<ArrayRead>,
    /// The bound of each value of an `and` or `lshr` by a constant.
    maxes: HashMap<String, u32>,
    /// Each `zext` to `i64`: its operand and its bound.
    indexes: HashMap<String, (Operand, u32, u32)>,
    /// Each pointer at a run-time index.
    dynamic: HashMap<String, Indexed>,
    /// The arrays read at a run-time index.
    read_at: Vec<(usize, usize)>,
    /// The arrays stored into at a run-time index (`crate::store`), each
    /// with its first such line.
    pub(crate) written: Vec<(usize, usize)>,
    /// The arrays a constant index reaches, each with its line.
    fixed: Vec<(usize, usize)>,
    /// Each pointer into an array: the array and the byte offset.
    ptrs: HashMap<String, (usize, u32)>,
    /// Each load: array, offset, width, value, line.
    loads: Vec<(usize, u32, u32, String, usize)>,
    /// The words stored by the blocks that return, once one returned.
    stored: Option<Vec<(usize, u32)>>,
    /// The first pointer parameter refused.
    refused: Option<Error>,
    /// External slice capacities `(ptr, capacity)`.
    slice_opts: &'a [(&'a str, u32)],
    /// Placed read-only slice parameters.
    slices: Vec<crate::slice::Slice>,
}

impl<'a> Reading<'a> {
    /// The reading of the function `body` (its lines) of module `ir`.
    pub(crate) fn new(ir: &'a str, body: &'a str, slice_opts: &'a [(&'a str, u32)]) -> Self {
        Reading {
            ir,
            body,
            slice_opts,
            ..Default::default()
        }
    }

    /// The slice preconditions read on the signature.
    pub(crate) fn slices(&self) -> &[crate::slice::Slice] {
        &self.slices
    }

    pub(crate) fn slice_arrays(&self) -> Vec<(String, usize, u32)> {
        self.slices
            .iter()
            .filter_map(|s| {
                let a = self.arrays.iter().position(|ar| ar.0 == s.ptr)?;
                Some((s.ptr.clone(), a, self.arrays[a].2.unwrap_or(8) / 8))
            })
            .collect()
    }

    pub(crate) fn record_slice_load(
        &mut self,
        r: &Reader,
        line: usize,
        a: usize,
        w: u32,
    ) -> Result<(), Error> {
        self.element(r, line, (a, 0), w)?;
        self.read_at.push((a, line));
        Ok(())
    }

    fn is_slice(&self, a: usize) -> bool {
        self.slices.iter().any(|s| s.ptr == self.arrays[a].0)
    }

    pub(crate) fn store_slice(&self, r: &Reader, line: usize, a: usize) -> Error {
        let msg = format!(
            "a store into slice `%{}`: only read-only `&[T]` slices are placed with a capacity",
            self.arrays[a].0
        );
        r.unsupported(line, msg)
    }

    /// Parameter `p` (its text) as an array: `None` when it is no pointer.
    /// `next` is the parameter after it (a slice's length).
    pub(crate) fn param(
        &mut self,
        r: &Reader,
        line: usize,
        p: &str,
        next: Option<&str>,
    ) -> Result<bool, Error> {
        if p.split_whitespace().next() != Some("ptr") {
            return Ok(false);
        }
        let name = last_two(p)
            .1
            .and_then(|t| t.strip_prefix('%'))
            .map(|n| n.trim_matches('"').to_string())
            .ok_or_else(|| r.syntax(line, "expected a named pointer parameter"))?;
        let bytes = p
            .split_once("dereferenceable(")
            .and_then(|(_, b)| b.split_once(')'))
            .and_then(|(n, _)| n.parse::<u32>().ok());
        let (true, Some(bytes)) = (p.split_whitespace().any(|t| t == "noalias"), bytes) else {
            match crate::slice::read_param(r, line, &name, p, next, self.slice_opts) {
                Ok((sl, bytes, w)) => {
                    self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
                    self.arrays.push((name, bytes, Some(w), None));
                    self.slices.push(sl);
                }
                Err(e) => drop(self.refused.get_or_insert(e)),
            }
            return Ok(true);
        };
        self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
        self.arrays.push((name, bytes, None, None));
        Ok(true)
    }

    /// Does a `getelementptr` of the module take `%name` as its index (of
    /// the target's index type)? A `zext` to `i64` is read as an index only
    /// then; any other is left to the reader, which refuses its type.
    fn indexes_ptr(&self, name: &str, target: crate::target::Target) -> bool {
        let at = format!("{} %{name}", target.index());
        self.body
            .lines()
            .filter(|l| l.contains("getelementptr"))
            .any(|l| l.split(", ").any(|t| t.trim() == at))
    }

    /// The index `%ix` a `getelementptr` reads, before its `zext`, with its
    /// width and bound: a `zext` to `i64` read as one; on a 32-bit target
    /// a `zext` to `i32` read as one (`crate::index_zext`, #545), else
    /// (#511) the word itself, bounded by its form (`and`, `lshr`, a
    /// `zext` below `2^K`, or a `phi` by `crate::index_phi`, #539) or by
    /// nothing.
    fn index(&self, ix: &str, target: crate::target::Target) -> Option<(Operand, u32, u32)> {
        let max = || {
            let phi = || crate::index_phi::bound(self.body, ix);
            self.maxes.get(ix).copied().or_else(phi).unwrap_or(u32::MAX)
        };
        match (self.indexes.get(ix), target.index_bits()) {
            (None, 32) => Some((Operand::Local(ix.into()), 32, max())),
            (at, _) => at.cloned(),
        }
    }

    /// The refusal of a pointer parameter, if one was refused: the reader
    /// gives it before reading the body.
    pub(crate) fn refusal(&mut self) -> Option<Error> {
        self.refused.take()
    }

    /// The array and byte offset of pointer operand `p` (`ptr %q`, or
    /// `ptr @G` of a constant global, `crate::table`), if it points into
    /// an array.
    fn ptr(&mut self, r: &Reader, line: usize, p: &str) -> Result<Option<(usize, u32)>, Error> {
        let Some(q) = p.strip_prefix("ptr") else {
            return Ok(None);
        };
        if let Some(g) = q.trim().strip_prefix('@') {
            let a = crate::table::place(self.ir, g.trim_matches('"'), &mut self.arrays)
                .map_err(|m| r.unsupported(line, m))?;
            return Ok(Some((a, 0)));
        }
        let Some(q) = q.trim().strip_prefix('%') else {
            return Ok(None);
        };
        Ok(self.ptrs.get(q.trim_matches('"')).copied())
    }

    /// The element of an access of width `w` at `(a, off)`: the bound
    /// proven on constants (the module documentation), and the array's
    /// one width.
    fn element(
        &mut self,
        r: &Reader,
        line: usize,
        (a, off): (usize, u32),
        w: u32,
    ) -> Result<u32, Error> {
        let (name, bytes, width, _) = &mut self.arrays[a];
        if w < 8 {
            return Err(r.unsupported(line, format!("an `i{w}` access to `%{name}`")));
        }
        if *width.get_or_insert(w) != w {
            return Err(r.unsupported(line, format!("accesses of two widths to `%{name}`")));
        }
        let size = w / 8;
        if !off.is_multiple_of(size) || off.checked_add(size).is_none_or(|end| end > *bytes) {
            return Err(r.unsupported(
                line,
                format!("an `i{w}` access at byte {off} of `%{name}` ({bytes} bytes): misaligned or past the array"),
            ));
        }
        Ok(off / size)
    }

    /// Instruction `s` of the block of `stores` and `insts` as a pointer
    /// or memory access: `true` when it is one.
    pub(crate) fn line(
        &mut self,
        r: &Reader,
        line: usize,
        s: &str,
        (stores, insts): (&mut Vec<Store>, &mut Vec<Inst>),
    ) -> Result<bool, Error> {
        let (name, rhs) = match s.split_once(" = ") {
            Some((n, x)) if n.starts_with('%') => (n[1..].trim_matches('"').to_string(), x.trim()),
            _ => (String::new(), s),
        };
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        match op {
            "getelementptr" => {
                let rest = rest.trim_start_matches("inbounds ").trim_start_matches("nuw ");
                let ps = parts(rest);
                let [ty, base, k] = ps.as_slice() else {
                    return Ok(false);
                };
                let stride = match *ty {
                    "i8" => Some(1),
                    t => t
                        .strip_prefix('[')
                        .and_then(|t| t.strip_suffix(" x i8]"))
                        .and_then(|n| n.trim().parse::<u32>().ok()),
                };
                if let Some(mut at) = base.strip_prefix("ptr %").and_then(|q| self.dynamic.get(q.trim_matches('"')).cloned()) {
                    let c = r.target.after_index(k).and_then(|k| k.trim().parse::<u32>().ok());
                    at.off = stride.zip(c).and_then(|(s, c)| s.checked_mul(c)).and_then(|d| at.off.checked_add(d)).ok_or_else(|| {
                        r.unsupported(line, format!("a pointer into `%{}` at two run-time indexes or past 2^32 bytes (`{}`)", self.arrays[at.array].0, ps[2]))
                    })?;
                    self.dynamic.insert(name, at);
                    return Ok(true);
                }
                let Some((a, off)) = self.ptr(r, line, base)? else {
                    return Ok(false);
                };
                if let Some(ix) = r.target.after_index(k).and_then(|k| k.strip_prefix('%')).map(|k| k.trim_matches('"'))
                    && let Some(stride @ (1 | 2 | 4)) = stride
                {
                    if let Some((x, from, max)) = self.index(ix, r.target) {
                        self.dynamic.insert(name, Indexed { array: a, off, stride, x, from, max });
                        return Ok(true);
                    }
                    if self.is_slice(a) {
                        let x = Operand::Local(ix.to_string());
                        self.dynamic.insert(name, Indexed { array: a, off, stride, x, from: r.target.index_bits(), max: 0 });
                        return Ok(true);
                    }
                }
                let k = r.target.after_index(k).and_then(|k| k.trim().parse::<u32>().ok());
                let (Some(stride), Some(k)) = (stride, k) else {
                    return Err(r.unsupported(
                        line,
                        format!("a pointer into `%{}` at a run-time index or of type `{ty}` (`{}`)", self.arrays[a].0, ps[2]),
                    ));
                };
                let Some(at) = stride.checked_mul(k).and_then(|d| off.checked_add(d)) else {
                    return Err(r.unsupported(
                        line,
                        format!("a pointer into `%{}` at an offset of 2^32 bytes or more", self.arrays[a].0),
                    ));
                };
                self.ptrs.insert(name, (a, at));
                Ok(true)
            }
            "load" => {
                let ps = parts(rest);
                let [ty, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                if let Some(at) = p
                    .strip_prefix("ptr %")
                    .and_then(|q| self.dynamic.get(q.trim_matches('"')).cloned())
                {
                    let w = r.ty(line, Some(ty))?;
                    let (k, left) = self.indexed(r, line, &at, w)?;
                    if w != at.stride * 8 || (!self.is_slice(at.array) && at.max >= left) {
                        return Err(self.unbounded(r, line, &at, w, left));
                    }
                    self.read_at.push((at.array, line));
                    let op = Op::Load(at.array, k, at.x);
                    insts.push(Inst { name, width: w, arg_width: at.from, op, line });
                    return Ok(true);
                }
                let Some(at) = self.ptr(r, line, p)? else {
                    return Ok(false);
                };
                if self.is_slice(at.0) {
                    let w = r.ty(line, Some(ty))?;
                    let op = Op::Load(at.0, self.element(r, line, at, w)?, Operand::Const(0));
                    self.read_at.push((at.0, line));
                    insts.push(Inst { name, width: w, arg_width: 64, op, line });
                    return Ok(true);
                }
                if stores.iter().any(|st| (st.0, st.1) == at) {
                    return Err(r.unsupported(line, "a load of a word after its store".into()));
                }
                let w = r.ty(line, Some(ty))?;
                self.element(r, line, at, w)?;
                self.fixed.push((at.0, line));
                self.loads.push((at.0, at.1, w, name, line));
                Ok(true)
            }
            "store" => {
                let ps = parts(rest);
                let [v, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                if let Some(at) = p
                    .strip_prefix("ptr %")
                    .and_then(|q| self.dynamic.get(q.trim_matches('"')).cloned())
                {
                    if self.is_slice(at.array) {
                        return Err(self.store_slice(r, line, at.array));
                    }
                    let (w, v) = r.typed(line, v)?;
                    let (k, left) = self.indexed(r, line, &at, w)?;
                    if self.arrays[at.array].3.is_some() {
                        return Err(r.unsupported(
                            line,
                            format!("a store into constant global `{}`", self.arrays[at.array].0),
                        ));
                    }
                    if w != at.stride * 8 || at.max >= left {
                        return Err(self.unbounded(r, line, &at, w, left));
                    }
                    self.written.push((at.array, line));
                    let (name, op) = (format!("store@{line}"), Op::Store(at.array, k, at.x, v));
                    insts.push(Inst { name, width: w, arg_width: at.from, op, line });
                    return Ok(true);
                }
                let Some(at) = self.ptr(r, line, p)? else {
                    return Ok(false);
                };
                if self.is_slice(at.0) {
                    return Err(self.store_slice(r, line, at.0));
                }
                let (w, v) = r.typed(line, v)?;
                if self.arrays[at.0].3.is_some() {
                    return Err(r.unsupported(
                        line,
                        format!("a store into constant global `{}`", self.arrays[at.0].0),
                    ));
                }
                self.element(r, line, at, w)?;
                self.fixed.push((at.0, line));
                stores.push((at.0, at.1, w, v, line));
                Ok(true)
            }
            // a word widened to an `i64` index, bounded on its form (the
            // module documentation); its uses must be run-time indexes. On a
            // 32-bit target the same when every use is one (#545,
            // `crate::index_zext`); else a word, bounded below `2^K`
            "zext" if rest.trim_end().strip_suffix(r.target.index()).is_some_and(|x| x.ends_with(" to ")) && (r.target.index_bits() == 32 || self.indexes_ptr(&name, r.target)) => {
                let src = rest.trim_start_matches("nneg ").trim_end().trim_end_matches(r.target.index()).trim_end().trim_end_matches(" to");
                let (from, x) = r.typed(line, src)?;
                let max = match &x {
                    Operand::Local(v) => self.maxes.get(v).copied().unwrap_or(u32::MAX),
                    Operand::Const(c) => *c,
                    Operand::Undef => u32::MAX,
                }
                .min(crate::ops::mask(from));
                if r.target.index_bits() == 32 && !crate::index_zext::part_of_access(self.body, &name, r.target) {
                    self.maxes.insert(name, crate::ops::mask(from));
                    return Ok(false);
                }
                self.indexes.insert(name, (x, from, max));
                Ok(true)
            }
            "zext" | "sext" if !self.arrays.is_empty() && rest.trim_end().ends_with(" to i64") => Err(r.unsupported(
                line,
                format!("a run-time index into an array (`%{name}`, widened to `i64`): the lifter bounds a `zext` that a `getelementptr` reads only"),
            )),
            "and" | "lshr" => {
                if let Some(m) = crate::table::const_mask_bound(r, line, op, rest) {
                    self.maxes.insert(name, m);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    /// The element `k` an access of width `w` at run-time pointer `at`
    /// steps from, and the array's words from there: the index must stay
    /// below their count, in steps of one word.
    fn indexed(
        &mut self,
        r: &Reader,
        line: usize,
        at: &Indexed,
        w: u32,
    ) -> Result<(u32, u32), Error> {
        let k = self.element(r, line, (at.array, at.off), w)?;
        Ok((k, self.arrays[at.array].1 / (w / 8) - k))
    }

    /// The refusal of a run-time access of width `w` at `at` whose step is
    /// not its width or whose bound is not below the `left` words.
    fn unbounded(&self, r: &Reader, line: usize, at: &Indexed, w: u32, left: u32) -> Error {
        let (array, bytes, ..) = &self.arrays[at.array];
        r.unsupported(
            line,
            format!("a run-time index into an array (`%{array}`, {bytes} bytes, an `i{w}` access in steps of {} bytes from byte {}) that the lifter bounds at {}: only steps of the access's width, below the {left} words from there", at.stride, at.off, at.max),
        )
    }

    /// The stores of a block that returns, as result words in word order
    /// (their widths and values); every block that returns must store the
    /// same words, each once.
    pub(crate) fn ret(
        &mut self,
        r: &Reader,
        line: usize,
        stores: &[Store],
    ) -> Result<(Vec<u32>, Vec<Operand>), Error> {
        let mut st = stores.to_vec();
        st.sort_by_key(|(a, off, ..)| (*a, *off));
        let words: Vec<(usize, u32)> = st.iter().map(|(a, off, ..)| (*a, *off)).collect();
        if words.windows(2).any(|p| p[0] == p[1]) {
            return Err(r.unsupported(line, "a word stored twice".into()));
        }
        if self.stored.get_or_insert_with(|| words.clone()) != &words {
            return Err(r.unsupported(line, "two returns that store different words".into()));
        }
        Ok(st.into_iter().map(|(_, _, w, v, _)| (w, v)).unzip())
    }

    /// The memory the function reads and writes, and its input parameters
    /// for the touched words (appended to the integer ones); `None` when it
    /// has no array.
    pub(crate) fn finish(self, r: &Reader) -> Result<Option<Read>, Error> {
        if self.arrays.is_empty() {
            return Ok(None);
        }
        let mut arrays = Vec::new();
        let mut base = 0u32;
        for (param, bytes, width, init) in &self.arrays {
            let width = width.unwrap_or(32);
            let a = Array {
                param: param.clone(),
                bytes: *bytes,
                width,
                base,
                init: init.as_ref().map(|b| crate::table::words(b, width)),
                shadow: None,
            };
            base = base
                .checked_add(a.len())
                .ok_or_else(|| r.unsupported(0, "data memory reaches 2^32 words".into()))?;
            arrays.push(a);
        }
        crate::store::shadows(r, &mut arrays, &self.written, &self.fixed, base)?;
        arrays
            .iter()
            .filter(|a| a.shadow.is_some())
            .try_fold(base, |acc, a| acc.checked_add(a.len()))
            .ok_or_else(|| r.unsupported(0, "data memory reaches 2^32 words".into()))?;
        let mut stored = self.stored.unwrap_or_default();
        crate::store::words(&arrays, &mut stored);
        for (a, _) in stored.iter().filter(|(a, _)| arrays[*a].shadow.is_none()) {
            let read_at = self.read_at.iter().find(|(b, _)| b == a);
            if let Some((_, line)) = read_at {
                return Err(r.unsupported(
                    *line,
                    format!(
                        "a run-time index into `%{}`, which the function stores",
                        arrays[*a].param
                    ),
                ));
            }
        }
        let mut touched: Vec<(usize, u32, u32, String, bool)> = Vec::new();
        for (a, off, w, name, line) in &self.loads {
            if touched.iter().any(|t| (t.0, t.1) == (*a, *off)) {
                return Err(r.unsupported(
                    *line,
                    format!(
                        "a word loaded twice (byte {off} of `%{}`)",
                        arrays[*a].param
                    ),
                ));
            }
            touched.push((*a, *off, *w, name.clone(), stored.contains(&(*a, *off))));
        }
        for (a, off) in &stored {
            if !touched.iter().any(|t| (t.0, t.1) == (*a, *off)) {
                let w = arrays[*a].width;
                touched.push((*a, *off, w, format!("{}@{off}", arrays[*a].param), true));
            }
        }
        touched.sort_by_key(|t| (t.0, t.1));
        let params = touched.iter().map(|t| (t.3.clone(), t.2)).collect();
        let words = touched
            .into_iter()
            .map(|(array, off, w, name, stored)| Word {
                array,
                index: off / (w / 8),
                name,
                stored,
            })
            .collect();
        Ok(Some((Memory { arrays, words }, params)))
    }
}
