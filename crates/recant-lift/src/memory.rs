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
//! word are refused), but in a function the trip fold merged
//! (`crate::trip_fold`, #722: `sha256::compress` loads `%h` before its
//! rounds' loop and again after it, in two blocks): there a second load of
//! a word of one width before any store of it reads the same input word,
//! and every later line reads the first load's name in its place. Every
//! store is in a block that returns (each such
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
//! **The data memory** (`crate::wrap`, `crate::memory_layout`): the arrays in parameter order,
//! each from its own base word, one data word per word of the array's
//! access width `w` (zero-extended to 32 bits), not per element of its
//! Rust type. Parameter arrays keep their exact length; constant global
//! tables with more than one word (`Array::init.is_some() && len > 1`)
//! reserve `len.checked_next_power_of_two()` slots (`Array::slot_len`,
//! #695) so offset-0 masked loads stay inside `msize` and elide backend
//! bounds guards. Read-only slices (`Array::slice`, #773) pad the same
//! way up to `Array::MAX_SLICE_PAD_SLOTS`; their bounds premise stays
//! at the exact capacity. `msize` is the sum of every array's `slot_len`
//! plus each written array's shadow `len`. An array accessed as `i32` is
//! `N / 4` data words, so the caller, and every function that shares an
//! array, must agree on its width.
//!
//! **Run-time indexes (#361, #368).** A `load iN` through a run-time
//! `getelementptr` (`crate::memory_index` reads the pointer, index, and
//! form bound) into an array that the function never stores (a read-only
//! parameter, or a constant global table, `crate::table`), with step
//! `N / 8`, is refused by name unless the access is of the array's one
//! width, aligned, and that bound is below the array's words left from
//! the element `k` the pointer steps from. The load is then the
//! instruction [`Op::Load`]: the lifter emits `v ^= m[base + k + x]`
//! (MXOR, the memory unchanged) into a fresh ancilla, and the uncompute
//! half's copy of it clears `v` again. The bound is the lifter's claim;
//! the certificates prove it again on the checker's own reading
//! (recant-smt `llvm_mem`, `lift_load`), and the backend keeps its bounds
//! guard on the access (its rule omits the guard only on a literal
//! address). A run-time index into an array the function stores at a
//! constant index is refused by name; a store at a run-time index is
//! `crate::store`'s (#387): its array is written, and the rules above
//! hold for the other arrays.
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
    /// The first data word of its history region, when a loop lifted as a
    /// loop stores into it (`crate::store_loop`): one word per word, 0
    /// before the loop, each word the loop overwrote after it.
    pub history: Option<u32>,
    /// Is it a read-only slice parameter placed with a capacity
    /// (`crate::slice`, #773)? Its slots round up like a table's.
    pub slice: bool,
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

    /// Largest padded slot count reserved for a constant global table (#695):
    /// keeps any single table well below `recant-backend::regs::MAX_BASE`
    /// (32,767 words) so padding a table with >16,384 words never pushes a
    /// previously compilable program over the backend memory cap.
    pub const MAX_PAD_SLOTS: u32 = 16_384;

    /// Largest padded slot count reserved for a read-only slice (#773).
    /// Smaller than [`Self::MAX_PAD_SLOTS`] so a function with several
    /// slices keeps headroom below `recant-backend::regs::MAX_BASE`
    /// (32,767 words). A function whose padded arrays together pass
    /// `MAX_BASE` still fails with `TooMuchMemory`.
    pub const MAX_SLICE_PAD_SLOTS: u32 = 4_096;

    /// Data-memory words reserved for this array (#695, #773). A constant
    /// global table with `1 < len <= MAX_PAD_SLOTS`, or a slice with
    /// `1 < len <= MAX_SLICE_PAD_SLOTS`, rounds up to the next power of
    /// two, so offset-0 masked loads stay inside `msize` and elide backend
    /// bounds guards. Every other array keeps its exact `len()`. Returns
    /// `None` if `width / 8 == 0` or rounding overflows `u32`.
    pub fn slot_len(&self) -> Option<u32> {
        let len = self.bytes.checked_div(self.width / 8)?;
        let max_pad = if self.init.is_some() {
            Some(Self::MAX_PAD_SLOTS)
        } else if self.slice {
            Some(Self::MAX_SLICE_PAD_SLOTS)
        } else {
            None
        };
        if max_pad.is_some_and(|cap| len > 1 && len <= cap) {
            len.checked_next_power_of_two()
        } else {
            Some(len)
        }
    }
}

/// A word the function touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Its array (an index of [`Memory::arrays`]).
    pub array: usize,
    /// Its element.
    pub index: u32,
    /// Its field width in bits (8, 16, or 32; equal to `Array::width` for uniform arrays).
    pub width: u32,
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
    /// Checked data memory size: every array's reserved `slot_len()`, and
    /// each shadow's and history region's `len()` (`crate::store`,
    /// `crate::store_loop`), or `None` on `u32` overflow.
    pub fn checked_msize(&self) -> Option<u32> {
        let primary = self
            .arrays
            .iter()
            .try_fold(0u32, |acc, a| acc.checked_add(a.slot_len()?))?;
        self.arrays.iter().try_fold(primary, |acc, a| {
            let regions = u32::from(a.shadow.is_some()) + u32::from(a.history.is_some());
            acc.checked_add(a.bytes.checked_div(a.width / 8)?.checked_mul(regions)?)
        })
    }

    /// The data memory's size: every array's reserved `slot_len()`, and each
    /// shadow's and history region's `len()` (`crate::store`,
    /// `crate::store_loop`).
    pub fn msize(&self) -> u32 {
        self.checked_msize().expect("data memory size fits in u32")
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

    /// Effective masking length for a run-time load of array `a` at element
    /// offset `k` (#695, #773). A slice masks only an offset-0 load with a
    /// run-time index (`const_idx` false) into a padded power-of-two
    /// `slot_len() > 1`; every other slice load is `0` (unmasked, bounded
    /// by its premise). Any other array masks by `slot_len()` at offset 0,
    /// else by `len() - k`.
    pub(crate) fn load_mask_len(&self, a: usize, k: u32, const_idx: bool) -> u32 {
        let arr = &self.arrays[a];
        if arr.shadow.is_some() && arr.slice {
            return arr.len() - k;
        }
        if arr.slice {
            if k == 0 && !const_idx {
                let slots = arr.slot_len().expect("slot_len checked by layout");
                if slots > 1 && slots.is_power_of_two() {
                    return slots;
                }
            }
            0
        } else if k == 0 {
            arr.slot_len().expect("slot_len checked by layout")
        } else {
            arr.len() - k
        }
    }
}

use crate::memory_index::Indexed;

/// A store of the block being read: array, byte offset, width, word, line.
pub(crate) type Store = (usize, u32, u32, Operand, usize);

/// The memory of a function, and the input parameters of its words.
pub(crate) type Read = (Memory, Vec<(String, u32)>);

/// An array as read: its name, bytes, width (once accessed) and a
/// global's bytes.
pub(super) type ArrayRead = (String, u32, Option<u32>, Option<Vec<u8>>);

/// The memory reading of a function, as its lines are read.
#[derive(Debug, Default)]
pub(crate) struct Reading<'a> {
    /// The module text (for its constant globals, `crate::table`).
    pub(super) ir: &'a str,
    /// The function's own lines (its `getelementptr`s).
    pub(super) body: &'a str,
    /// The arrays, in parameter order, then the globals (widths set by
    /// the first access; a global's bytes).
    pub(super) arrays: Vec<ArrayRead>,
    /// The bound of each value of an `and` or `lshr` by a constant.
    pub(super) maxes: HashMap<String, u32>,
    /// Each `zext` to `i64`: its operand and its bound.
    pub(super) indexes: HashMap<String, (Operand, u32, u32)>,
    /// Each pointer at a run-time index.
    pub(super) dynamic: HashMap<String, Indexed>,
    /// The arrays read at a run-time index.
    pub(super) read_at: Vec<(usize, usize)>,
    /// The arrays stored into at a run-time index (`crate::store`), each
    /// with its first such line.
    pub(crate) written: Vec<(usize, usize)>,
    /// The arrays a constant index reaches, each with its line.
    pub(super) fixed: Vec<(usize, usize)>,
    /// Each pointer into an array: the array and the byte offset.
    pub(super) ptrs: HashMap<String, (usize, u32)>,
    /// Each load: array, offset, width, value, line.
    pub(super) loads: Vec<(usize, u32, u32, String, usize)>,
    /// Each load of a word loaded before (`crate::memory_layout`): the
    /// first load's name, which later lines read in its place.
    pub(super) reloads: HashMap<String, String>,
    /// Whether the trip fold merged the function's blocks (`crate::trip_fold`):
    /// only then is a word loaded again read ([`Reading::reload`]).
    pub(crate) folded: bool,
    /// Whether `crate::local` expanded an `llvm.memcpy` into load/store words:
    /// only then may an expanded `memcpy` load reload a `readonly` array word.
    pub(crate) copied: bool,
    /// Indices of `readonly` fixed-size `noalias` array parameters.
    pub(super) readonly_arrays: Vec<usize>,
    /// The words stored by the blocks that return, once one returned: (array, offset, width).
    pub(super) stored: Option<Vec<(usize, u32, u32)>>,
    /// Accessed constant-offset field spans `(offset, width)` per array.
    pub(super) spans: HashMap<usize, Vec<(u32, u32)>>,
    /// The first pointer parameter refused.
    refused: Option<Error>,
    /// External slice capacities `(ptr, capacity)`.
    slice_opts: &'a [(&'a str, u32)],
    /// Placed read-only slice parameters.
    pub(super) slices: Vec<crate::slice::Slice>,
    pub(super) writable_slices: Vec<usize>,
    /// Pointer-load SSA names bound to virtual read-only field slices (#1458).
    pub(super) field_ptr_loads: Vec<String>,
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

    pub(crate) fn record_slice_store(
        &mut self,
        r: &Reader,
        line: usize,
        a: usize,
        w: u32,
    ) -> Result<(), Error> {
        if !self.writable_slices.contains(&a) {
            return Err(self.store_slice(r, line, a));
        }
        self.element(r, line, (a, 0), w)?;
        self.written.push((a, line));
        Ok(())
    }

    pub(super) fn is_slice(&self, a: usize) -> bool {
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
                    if !p.split_whitespace().any(|a| a == "readonly") {
                        self.writable_slices.push(self.arrays.len());
                    }
                    self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
                    self.arrays.push((name, bytes, Some(w), None));
                    self.slices.push(sl);
                }
                Err(e) => drop(self.refused.get_or_insert(e)),
            }
            return Ok(true);
        };
        if p.split_whitespace().any(|t| t == "readonly") {
            self.readonly_arrays.push(self.arrays.len());
        }
        self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
        self.arrays.push((name, bytes, None, None));
        Ok(true)
    }

    /// The refusal of a pointer parameter, if one was refused: the reader
    /// gives it before reading the body.
    pub(crate) fn refusal(&mut self) -> Option<Error> {
        self.refused.take()
    }

    /// The array and byte offset of pointer operand `p` (`ptr %q`, or
    /// `ptr @G` of a constant global, `crate::table`), if it points into
    /// an array.
    pub(super) fn ptr(
        &mut self,
        r: &Reader,
        line: usize,
        p: &str,
    ) -> Result<Option<(usize, u32)>, Error> {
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

    /// The element of a uniform-width access of width `w` at `(a, off)`
    /// (run-time indexed arrays, slices, and constant global tables): the bound
    /// proven on constants (the module documentation), and the array's
    /// one width.
    pub(super) fn element(
        &mut self,
        r: &Reader,
        line: usize,
        (a, off): (usize, u32),
        w: u32,
    ) -> Result<u32, Error> {
        let (name, bytes, width, _) = &mut self.arrays[a];
        if !(8..=32).contains(&w) {
            return Err(r.unsupported(line, format!("an `i{w}` access to `%{name}`")));
        }
        if self
            .spans
            .get(&a)
            .is_some_and(|ss| ss.iter().any(|&(_, pw)| pw != w))
            || *width.get_or_insert(w) != w
        {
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

    /// Check a constant-offset access of width `w` at `(a, off)` on a non-slice
    /// array: allows mixed-width non-overlapping aligned fields (and `i64` in
    /// two-word mode) on fixed-offset pointer parameters, while keeping
    /// single-width uniformity on constant globals and run-time indexed arrays.
    fn fixed_access(
        &mut self,
        r: &Reader,
        line: usize,
        (a, off): (usize, u32),
        w: u32,
    ) -> Result<(), Error> {
        let uniform = self.arrays[a].3.is_some()
            || self.read_at.iter().any(|(b, _)| *b == a)
            || self.written.iter().any(|(b, _)| *b == a);
        if uniform {
            self.element(r, line, (a, off), w)?;
            return Ok(());
        }
        let (name, bytes, width, _) = &mut self.arrays[a];
        if !matches!(w, 8 | 16 | 32) && !(w == 64 && r.two64) {
            return Err(r.unsupported(line, format!("an `i{w}` access to `%{name}`")));
        }
        let size = w / 8;
        if !off.is_multiple_of(size) || off.checked_add(size).is_none_or(|end| end > *bytes) {
            return Err(r.unsupported(
                line,
                format!("an `i{w}` access at byte {off} of `%{name}` ({bytes} bytes): misaligned or past the array"),
            ));
        }
        let spans = self.spans.entry(a).or_default();
        for &(poff, pw) in spans.iter() {
            if (poff, pw) == (off, w) {
                return Ok(());
            }
            let psize = pw / 8;
            if off < poff + psize && poff < off + size {
                return Err(r.unsupported(
                    line,
                    format!(
                        "overlapping accesses at byte {off} (`i{w}`) and byte {poff} (`i{pw}`) of `%{name}`"
                    ),
                ));
            }
        }
        spans.push((off, w));
        let unit = w.min(32);
        *width = Some(width.map_or(unit, |prev| prev.min(unit)));
        Ok(())
    }

    /// Instruction `s` of the block of `stores` and `insts` as a pointer
    /// or memory access: `true` when it is one (`past_entry` is `true`
    /// outside the entry block, where an entry panic guard dominates).
    pub(crate) fn line(
        &mut self,
        r: &Reader,
        line: usize,
        s: &str,
        past_entry: bool,
        (stores, insts): (&mut Vec<Store>, &mut Vec<Inst>),
    ) -> Result<bool, Error> {
        let (name, rhs) = match s.split_once(" = ") {
            Some((n, x)) if n.starts_with('%') => (n[1..].trim_matches('"').to_string(), x.trim()),
            _ => (String::new(), s),
        };
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        match op {
            "getelementptr" => self.gep(r, line, name, rest, past_entry),
            "load" => {
                let ps = parts(rest);
                let [ty, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                if ty.trim() == "ptr" {
                    return if self.field_ptr_loads.iter().any(|f| f == &name) {
                        Ok(true)
                    } else {
                        Err(r.unsupported(line, "undeclared pointer load (`load ptr`)".into()))
                    };
                }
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
                    insts.push(Inst {
                        name,
                        width: w,
                        arg_width: at.from,
                        op,
                        line,
                    });
                    return Ok(true);
                }
                let Some(at) = self.ptr(r, line, p)? else {
                    return Ok(false);
                };
                if self.is_slice(at.0) {
                    let w = r.ty(line, Some(ty))?;
                    let op = Op::Load(at.0, self.element(r, line, at, w)?, Operand::Const(0));
                    self.read_at.push((at.0, line));
                    insts.push(Inst {
                        name,
                        width: w,
                        arg_width: r.target.index_bits(),
                        op,
                        line,
                    });
                    return Ok(true);
                }
                let w = if r.two64 && ty.trim() == "i64" {
                    64
                } else {
                    r.ty(line, Some(ty))?
                };
                self.fixed_access(r, line, at, w)?;
                if w == 64 {
                    if stores
                        .iter()
                        .any(|st| st.0 == at.0 && (st.1 == at.1 || st.1 == at.1 + 4))
                    {
                        return Err(r.unsupported(line, "a load of a word after its store".into()));
                    }
                    self.fixed.push((at.0, line));
                    self.loads
                        .push((at.0, at.1, 32, format!("{name}.lo"), line));
                    self.loads
                        .push((at.0, at.1 + 4, 32, format!("{name}.hi"), line));
                    return Ok(true);
                }
                if stores.iter().any(|st| (st.0, st.1) == at) {
                    return Err(r.unsupported(line, "a load of a word after its store".into()));
                }
                self.fixed.push((at.0, line));
                if !self.reload(&name, (at.0, at.1, w)) {
                    self.loads.push((at.0, at.1, w, name, line));
                }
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
                    if self.is_slice(at.array) && !self.writable_slices.contains(&at.array) {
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
                    if w != at.stride * 8 || (!self.is_slice(at.array) && at.max >= left) {
                        return Err(self.unbounded(r, line, &at, w, left));
                    }
                    self.written.push((at.array, line));
                    let (name, op) = (format!("store@{line}"), Op::Store(at.array, k, at.x, v));
                    insts.push(Inst {
                        name,
                        width: w,
                        arg_width: at.from,
                        op,
                        line,
                    });
                    return Ok(true);
                }
                let Some(at) = self.ptr(r, line, p)? else {
                    return Ok(false);
                };
                if self.is_slice(at.0) {
                    return Err(self.store_slice(r, line, at.0));
                }
                if self.arrays[at.0].3.is_some() {
                    return Err(r.unsupported(
                        line,
                        format!("a store into constant global `{}`", self.arrays[at.0].0),
                    ));
                }
                if r.two64 && v.trim_start().starts_with("i64 ") {
                    self.fixed_access(r, line, at, 64)?;
                    let tok = v.split_whitespace().last().unwrap_or_default();
                    let (lo, hi) = if let Some(n) = tok.strip_prefix('%') {
                        let n = n.trim_matches('"');
                        (
                            Operand::Local(format!("{n}.lo")),
                            Operand::Local(format!("{n}.hi")),
                        )
                    } else if let Ok(k) = tok.parse::<i64>() {
                        let u = k as u64;
                        (Operand::Const(u as u32), Operand::Const((u >> 32) as u32))
                    } else {
                        return Err(r.unsupported(line, format!("64-bit store operand `{v}`")));
                    };
                    self.fixed.push((at.0, line));
                    stores.push((at.0, at.1, 32, lo, line));
                    stores.push((at.0, at.1 + 4, 32, hi, line));
                    return Ok(true);
                }
                let (w, v) = r.typed(line, v)?;
                self.fixed_access(r, line, at, w)?;
                self.fixed.push((at.0, line));
                stores.push((at.0, at.1, w, v, line));
                Ok(true)
            }
            "zext" | "sext" | "and" | "lshr" => self.index_op(r, line, name, op, rest),
            _ => Ok(false),
        }
    }
}
