//! The checker's reading of memory (#360), written apart from the
//! lifter's (`recant_lift::memory`). Trusted code, with the rest of
//! [`crate::llvm_ir`].
//!
//! **The LLVM memory a function may touch.** A pointer parameter must be
//! `noalias` with `dereferenceable(N)`: `N` bytes that, while the
//! function runs, no access through any other pointer reaches (LLVM
//! Language Reference, `noalias` and `dereferenceable`). So the bytes
//! change only by the function's own stores, and its loads read what the
//! caller left there, or what the function stored before. Any other
//! pointer parameter is refused.
//!
//! **Slices (#466)** are refused by name. rustc passes `&[T]` and
//! `&mut [T]` as two parameters, `ptr %s.0` (no `dereferenceable`) and
//! `i64 %s.1` (the length). The data memory's size and each array's base
//! are fixed when the program is lifted, and the IR bounds the length
//! only by its `range`, so no layout of fixed data words holds the slice.
//!
//! **The accesses read.** A pointer into such an array is the parameter
//! or `getelementptr [inbounds] [nuw] i8, ptr %q, i64 K` (or `[S x i8]`,
//! stride `S`) from one, `K` a constant; any other index is refused. A
//! `load iN` or `store iN` through it must be of one width per array,
//! aligned to its size and inside the array (`offset + N / 8 <= bytes`),
//! else refused. Its word is the element `offset / (N / 8)`.
//!
//! **The words as values.** Each word is loaded at most once (but in a
//! function the trip fold merged, where a word loaded again before its
//! store is the first load's value: `crate::llvm_mem_reload`), no load of
//! a word follows its store, and every store is in a block that returns,
//! each such block storing the same words, each once. Then every load
//! reads the caller's word, whatever path led to it, and the stores are
//! seen only by the caller, after the return. So the function is read as
//! a scalar function: after its integer parameters, one parameter per
//! word it touches (array, then element order; the load's name, or
//! `<array>@<offset>` for a word stored and never loaded, of the
//! array's width, `noundef`: the caller's words are values), and after its
//! returned words, one result word per word it stores, in the same order.
//! A load is then no instruction: its value is its word's parameter.
//!
//! **The layout** of the arrays in the data memory, which the lifter's
//! wrapper must use (`crate::lift_mem` checks it): the arrays in
//! parameter order, each from its own base, one data word per word of
//! the array's access width (not per element of its Rust type: callers
//! and functions sharing an array must agree on the width). Parameter
//! arrays keep their exact length; constant global tables with more than
//! one word (`init.is_some() && len > 1`) reserve
//! `len.checked_next_power_of_two()` slots ([`Array::slot_len`], #695)
//! so offset-0 masked loads stay inside `msize`; read-only slices
//! ([`Array::slice`], #773) pad the same way up to
//! [`Array::MAX_SLICE_PAD_SLOTS`], their bounds premise still the exact
//! capacity. `msize` is the sum of every array's `slot_len` plus each
//! written array's shadow `len`.

//!
//! **Run-time indexes and tables (#361).** A constant global array
//! ([`crate::llvm_table`]) is an array too, after the parameters in the
//! order the function first names it, with its words ([`Array::init`]).
//! A `load iN` through `getelementptr [inbounds] [nuw] T, ptr %q, i64
//! %k`, `%q` a pointer at a constant byte offset into an array (the array
//! itself, or a constant `getelementptr` from it), `T` a step of `N / 8`
//! bytes (`i8`, `[2 x i8]`, `[4 x i8]`, #368) and `%k` a `zext [nneg] iK
//! %x to i64`, is the instruction [`Kind::Load`]: the word at data address
//! `base + zext(%x)` of the data memory [`DATA`], `base` the data word of
//! the element the pointer steps from, which the certificates that read
//! it declare ([`declare`]), with each table's words at its base and each
//! narrow array's words below `2^N` as premises. Such a load must be of
//! the array's one width, aligned, from an array the function never
//! stores, and the index's bound is not assumed: the
//! lift and lift-sim certificates claim `%x` below the words left from
//! that element (and not poison) wherever the load runs
//! (`crate::llvm_walk`'s `oob`), and the structural check proves it by a
//! lemma on the index's definition (`crate::lift_load`).
//! [`crate::llvm_mem_index`] reads `getelementptr` steps and `zext`
//! indexes (including 32-bit targets, [`crate::llvm_index_zext`], #545);
//! any other run-time index, a step that is not the load's width and a
//! `sext` index are refused. A store at a run-time index is [`crate::llvm_store`]'s
//! (#387).

use crate::llvm_ir::{Arg, Blk, Ins, Kind, Param, arg, split_top, width, width_with};
use crate::llvm_target::Target;
use crate::smtlib::{Script, Sort, app, eq, lit};

/// The data memory a run-time index reads, an SMT array of words.
pub const DATA: &str = "data";

use std::collections::HashMap;

/// An array passed by reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Array {
    /// The parameter.
    pub name: String,
    /// Its bytes.
    pub bytes: u32,
    /// The width of its accesses (32 with none).
    pub width: u32,
    /// Its first data word.
    pub base: u32,
    /// A constant global's words (its name is `@<global>`).
    pub init: Option<Vec<u32>>,
    /// Its shadow's first data word, when the function stores into it at
    /// a run-time index (#387, [`crate::llvm_store`]).
    pub shadow: Option<u32>,
    /// Its history region's first data word, when a store loop stores
    /// into it ([`crate::llvm_store_loop`]).
    pub history: Option<u32>,
    /// Is it a read-only slice placed with a capacity
    /// ([`crate::llvm_slice`], #773)? Its slots round up like a table's.
    pub slice: bool,
}

impl Array {
    /// Its words: one per word of the access width.
    pub fn len(&self) -> u32 {
        self.bytes / (self.width / 8)
    }

    /// Does it hold no word?
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Largest padded slot count reserved for a constant global table (#695):
    /// lockstep with `recant_lift::memory::Array::MAX_PAD_SLOTS` so padding a
    /// table with >16,384 words never pushes it over the backend's 32,767-word
    /// `MAX_BASE` limit.
    pub const MAX_PAD_SLOTS: u32 = 16_384;

    /// Largest padded slot count reserved for a read-only slice (#773):
    /// lockstep with `recant_lift::memory::Array::MAX_SLICE_PAD_SLOTS`.
    /// Smaller than [`Self::MAX_PAD_SLOTS`] so a function with several
    /// slices keeps headroom below the backend's 32,767-word `MAX_BASE`.
    /// A function whose padded arrays together pass `MAX_BASE` still
    /// fails with `TooMuchMemory`.
    pub const MAX_SLICE_PAD_SLOTS: u32 = 4_096;

    /// Data-memory words reserved for this array (#695, #773). A constant
    /// global table with `1 < len <= MAX_PAD_SLOTS`, or a slice with
    /// `1 < len <= MAX_SLICE_PAD_SLOTS`, rounds up to the next power of
    /// two, so offset-0 masked loads stay inside `msize`. Every other
    /// array keeps its exact `len()`. Returns `None` if `width / 8 == 0`
    /// or rounding overflows `u32`.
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
    /// Its array, an index of [`Memory::arrays`].
    pub array: usize,
    /// Its element.
    pub index: u32,
    /// Its field width in bits (8, 16, or 32; 64 before two-word expansion).
    pub width: u32,
    /// The function stores it.
    pub stored: bool,
}

/// A function's arrays and the words it touches (the module documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memory {
    /// The arrays, in parameter order.
    pub arrays: Vec<Array>,
    /// The words, in array and element order.
    pub words: Vec<Word>,
    /// The data memory's size.
    pub msize: u32,
    /// A load reads at a run-time index ([`Kind::Load`]).
    pub indexed: bool,
}

impl Memory {
    /// The data word of word `w`.
    pub fn address(&self, w: &Word) -> u32 {
        self.arrays[w.array].base + w.index
    }
}

/// Declare the data memory [`DATA`] for `f`, when a load of `f` reads at a
/// run-time index: the premises, each narrow array's words (#368,
/// [`narrow`]) and each table's words at its base, named
/// `pre_table_<array>`.
pub fn declare(s: &mut Script, f: &crate::llvm_ir::Func) -> Option<Vec<(String, String)>> {
    let m = f.memory.as_ref().filter(|m| m.indexed)?;
    s.declare(DATA, Sort::Mem);
    let mut pre = narrow(f, DATA);
    for (k, a) in m.arrays.iter().enumerate() {
        let Some(ws) = &a.init else { continue };
        let at = ws.iter().enumerate().map(|(i, w)| {
            let addr = lit(32, u64::from(a.base) + i as u64);
            eq(&app("select", &[DATA, &addr]), &lit(32, u64::from(*w)))
        });
        pre.push((
            format!("pre_table_{k}"),
            crate::smtlib::and(&at.collect::<Vec<_>>()),
        ));
    }
    Some(pre)
}

/// The caller's precondition on a narrow array read at a run-time index
/// (#368): each word of an array of width `w` below 32, not a table, that
/// a run-time load of `f` reads is below `2^w` in the data memory `mem`,
/// named `pre_narrow_<array>`. The layout puts each element zero-extended
/// in its data word, so the word a load reads is its element; the caller
/// (the loader, for its arguments) must keep that layout. `lift-mem`
/// states it beside `pre_word_*` (`crate::lift_mem`), and the `lift` and
/// `lift-sim` certificates assume it ([`declare`]).
pub fn narrow(f: &crate::llvm_ir::Func, mem: &str) -> Vec<(String, String)> {
    crate::llvm_table::narrow_premises(f, mem)
}

impl Memory {
    /// Each run-time load and store of `blocks` given its array's base and
    /// length; a written array's at its shadow ([`crate::llvm_store`]).
    pub(crate) fn place(&self, blocks: &mut [Blk]) {
        for i in blocks.iter_mut().flat_map(|b| &mut b.insts) {
            if let Kind::Load {
                array,
                off,
                base,
                len,
                ..
            }
            | Kind::Store {
                array,
                off,
                base,
                len,
                ..
            } = &mut i.kind
            {
                let a = &self.arrays[*array];
                let first = a.shadow.unwrap_or(a.base);
                (*base, *len) = (first + *off, a.len() - *off);
            }
        }
    }

    /// Does the function store into an array at a run-time index (#387)?
    pub fn written(&self) -> bool {
        self.arrays.iter().any(|a| a.shadow.is_some())
    }
}

/// An array as read: name, bytes, width (once accessed), a global's bytes.
type ArrayRead = (String, u32, Option<u32>, Option<Vec<u8>>);

/// The reading of a function's memory, line by line.
#[derive(Debug, Default)]
pub(crate) struct Reader<'a> {
    /// The module (its constant globals).
    pub(super) ir: &'a str,
    /// The function's own lines (its `getelementptr`s).
    pub(super) body: &'a str,
    /// Each `zext` read as an index (to `i64`, or to `i32`, #545): its
    /// operand and that operand's width.
    pub(super) index: HashMap<String, (Arg, u32)>,
    /// Each pointer at a run-time index: array, the byte offset it steps
    /// from, its step in bytes, index, index width.
    pub(super) at_index: HashMap<String, (usize, u32, u32, Arg, u32)>,
    /// The arrays a run-time index reads.
    pub(super) indexed: Vec<usize>,
    /// The run-time load or store the last line read, for the reader to
    /// add.
    pub(crate) access: Option<Ins>,
    /// The arrays a run-time index stores into (#387).
    pub(super) written: Vec<usize>,
    /// The arrays a constant index reaches.
    fixed: Vec<usize>,
    /// Name, bytes, width (once accessed) and a global's bytes of each
    /// array.
    pub(super) arrays: Vec<ArrayRead>,
    /// Each pointer: array and byte offset.
    pub(super) ptrs: HashMap<String, (usize, u32)>,
    /// Each load: the word (array, offset), its width and its name.
    pub(super) loads: Vec<((usize, u32), u32, String)>,
    /// Whether the trip fold merged the function's blocks: only then is a
    /// word loaded again read (`crate::llvm_mem_reload`, #722).
    pub(crate) folded: bool,
    /// Whether `crate::llvm_alloca` expanded an `llvm.memcpy`: only then may
    /// an expanded `memcpy` load reload a `readonly` array word.
    pub(crate) copied: bool,
    /// Indices of `readonly` fixed-size `noalias` array parameters.
    pub(super) readonly_arrays: Vec<usize>,
    /// Each load of a word loaded before, and the first load's name as
    /// the later lines read it (`crate::llvm_mem_reload`).
    pub(super) reloads: std::collections::BTreeMap<String, String>,
    /// The current block's stores: word, width, value.
    stores: Vec<((usize, u32), u32, Arg)>,
    /// The words the returning blocks store: (array, offset, width).
    stored: Option<Vec<(usize, u32, u32)>>,
    /// Accessed constant-offset field spans `(offset, width)` per array.
    pub(super) spans: HashMap<usize, Vec<(u32, u32)>>,
    /// Whether 64-bit constant-offset struct fields are read (for `llvm_two64`).
    allow_64: bool,
    /// External slice capacities `(ptr, capacity)`.
    slice_opts: &'a [(&'a str, u32)],
    /// Placed read-only slice parameters.
    pub(super) slices: Vec<crate::llvm_slice::Slice>,
    pub(super) mutable_slices: Vec<usize>,
    /// Pointer-load SSA names bound to virtual read-only field slices (#1458).
    pub(super) field_ptr_loads: Vec<String>,
    /// The module's target (#511): the type of an index.
    pub(super) target: Option<Target>,
}

impl<'a> Reader<'a> {
    /// The reader of the function `body` (its lines) of module `ir` of
    /// `target`.
    pub(crate) fn new(
        ir: &'a str,
        body: &'a str,
        slice_opts: &'a [(&'a str, u32)],
        target: Target,
        allow_64: bool,
    ) -> Self {
        Reader {
            ir,
            body,
            allow_64,
            slice_opts,
            target: Some(target),
            ..Reader::default()
        }
    }

    pub(crate) fn slices(&self) -> &[crate::llvm_slice::Slice] {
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

    pub(crate) fn record_slice_load(&mut self, a: usize, ty: &str) -> Result<u32, String> {
        let w = self.access((a, 0), ty)?;
        self.indexed.push(a);
        Ok(w)
    }

    pub(super) fn is_slice(&self, a: usize) -> bool {
        self.slices.iter().any(|s| s.ptr == self.arrays[a].0)
    }

    /// Parameter `p` as an array (`true`), or no pointer (`false`);
    /// `after` is the parameter that follows it.
    pub(crate) fn param(&mut self, p: &str, after: Option<&str>) -> Result<bool, String> {
        let toks: Vec<&str> = p.split_whitespace().collect();
        if toks.first() != Some(&"ptr") {
            return Ok(false);
        }
        let name = toks
            .last()
            .and_then(|t| t.strip_prefix('%'))
            .ok_or(format!("pointer parameter `{p}` has no name"))?
            .trim_matches('"')
            .to_string();
        let bytes = toks
            .iter()
            .find_map(|t| t.strip_prefix("dereferenceable("))
            .and_then(|t| t.strip_suffix(')'))
            .and_then(|n| n.parse::<u32>().ok());
        match (toks.contains(&"noalias"), bytes) {
            (true, Some(b)) => {
                if toks.contains(&"readonly") {
                    self.readonly_arrays.push(self.arrays.len());
                }
                self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
                self.arrays.push((name, b, None, None));
                Ok(true)
            }
            _ => {
                let target = self.target.ok_or("a reader with no target")?;
                let (sl, b, w) =
                    crate::llvm_slice::read_param(&name, p, after, (self.slice_opts, target))?;
                if !toks.contains(&"readonly") {
                    self.mutable_slices.push(self.arrays.len());
                }
                self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
                self.arrays.push((name, b, Some(w), None));
                self.slices.push(sl);
                Ok(true)
            }
        }
    }

    pub(super) fn pointer(&mut self, t: &str) -> Result<Option<(usize, u32)>, String> {
        let Some(n) = t.trim().strip_prefix("ptr ").map(str::trim) else {
            return Ok(None);
        };
        if let Some(g) = n.strip_prefix('@') {
            return crate::llvm_table::place(self.ir, g.trim_matches('"'), &mut self.arrays)
                .map(|k| Some((k, 0)));
        }
        let Some(n) = n.strip_prefix('%') else {
            return Ok(None);
        };
        Ok(self.ptrs.get(n.trim_matches('"')).copied())
    }

    /// The width of a uniform-width access to word `at` of `iN` (run-time
    /// indexed arrays, slices, and constant global tables): one per array,
    /// aligned, inside it.
    pub(super) fn access(&mut self, at: (usize, u32), ty: &str) -> Result<u32, String> {
        let w = width(ty)?;
        let (name, bytes, had, _) = &mut self.arrays[at.0];
        let size = w / 8;
        if w < 8
            || self
                .spans
                .get(&at.0)
                .is_some_and(|ss| ss.iter().any(|&(_, pw)| pw != w))
            || *had.get_or_insert(w) != w
        {
            return Err(format!("an `{ty}` access to `%{name}` of another width"));
        }
        if !at.1.is_multiple_of(size) || at.1.checked_add(size).is_none_or(|e| e > *bytes) {
            return Err(format!(
                "an `{ty}` access at byte {} of `%{name}` ({bytes} bytes)",
                at.1
            ));
        }
        Ok(w)
    }

    /// Check a constant-offset access of `ty` at `at` on a non-slice array:
    /// allows mixed-width non-overlapping aligned fields (and `i64` when
    /// `allow_64`) on fixed-offset pointer parameters, while keeping
    /// single-width uniformity on constant globals and run-time indexed arrays.
    fn fixed_access(&mut self, at: (usize, u32), ty: &str) -> Result<u32, String> {
        let uniform = self.arrays[at.0].3.is_some()
            || self.indexed.contains(&at.0)
            || self.written.contains(&at.0);
        if uniform {
            return self.access(at, ty);
        }
        let w = width_with(ty, self.allow_64)?;
        let (name, bytes, had, _) = &mut self.arrays[at.0];
        if w < 8 {
            return Err(format!("an `{ty}` access to `%{name}` of another width"));
        }
        let size = w / 8;
        if !at.1.is_multiple_of(size) || at.1.checked_add(size).is_none_or(|e| e > *bytes) {
            return Err(format!(
                "an `{ty}` access at byte {} of `%{name}` ({bytes} bytes)",
                at.1
            ));
        }
        let spans = self.spans.entry(at.0).or_default();
        for &(poff, pw) in spans.iter() {
            if (poff, pw) == (at.1, w) {
                return Ok(w);
            }
            let psize = pw / 8;
            if at.1 < poff + psize && poff < at.1 + size {
                return Err(format!(
                    "overlapping accesses at byte {} (`{ty}`) and byte {poff} (`i{pw}`) of `%{name}`",
                    at.1
                ));
            }
        }
        spans.push((at.1, w));
        let unit = w.min(32);
        *had = Some(had.map_or(unit, |prev| prev.min(unit)));
        Ok(w)
    }

    /// Line `name = op tail` as a pointer or an access (`true`).
    pub(crate) fn line(
        &mut self,
        name: Option<&str>,
        op: &str,
        tail: &str,
    ) -> Result<bool, String> {
        match op {
            "zext" => self.zext(name, tail),
            "getelementptr" => self.gep(name, tail),
            "load" => {
                let ps = split_top(tail);
                if ps.first().is_some_and(|t| t.trim() == "ptr") {
                    return self.check_field_ptr_load(name);
                }
                let indexed = ps
                    .get(1)
                    .and_then(|p| p.trim().strip_prefix("ptr %"))
                    .and_then(|p| self.at_index.get(p.trim_matches('"')).cloned());
                if let Some((a, at, step, idx, from)) = indexed {
                    let w = self.access((a, at), ps[0].trim())?;
                    if w != step * 8 {
                        return Err(format!(
                            "a run-time load of `{}` in steps of {step} bytes",
                            ps[0].trim()
                        ));
                    }
                    self.indexed.push(a);
                    let kind = Kind::Load {
                        array: a,
                        off: at / step,
                        base: 0,
                        len: 0,
                        idx,
                        from,
                    };
                    self.access = Some(Ins {
                        name: Some(name.ok_or("a load of no value")?.to_string()),
                        width: w,
                        kind,
                    });
                    return Ok(true);
                }
                let Some(at) = (match ps.get(1) {
                    Some(p) => self.pointer(p)?,
                    None => None,
                }) else {
                    return Ok(false);
                };
                let n = name.ok_or("a load of no value")?;
                if self.is_slice(at.0) {
                    let w = self.access(at, ps[0].trim())?;
                    self.indexed.push(at.0);
                    let from = self.target.map_or(64, Target::bits);
                    self.access = Some(crate::llvm_slice::const_load(n, w, at.0, at.1, from));
                    return Ok(true);
                }
                let w = self.fixed_access(at, ps[0].trim())?;
                self.fixed.push(at.0);
                if self.stores.iter().any(|(s, ..)| *s == at) {
                    return Err("a load of a word after its store".to_string());
                }
                if self.reload(n, at, w) {
                    return Ok(true);
                }
                if self.loads.iter().any(|(l, ..)| *l == at) {
                    return Err("a word loaded twice".to_string());
                }
                self.loads.push((at, w, n.to_string()));
                Ok(true)
            }
            "store" => {
                let ps = split_top(tail);
                let indexed = ps
                    .get(1)
                    .and_then(|p| p.trim().strip_prefix("ptr %"))
                    .and_then(|p| self.at_index.get(p.trim_matches('"')).cloned());
                if let Some(at) = indexed {
                    return self.store_at(ps[0], at);
                }
                let Some(at) = (match ps.get(1) {
                    Some(p) => self.pointer(p)?,
                    None => None,
                }) else {
                    return Ok(false);
                };
                if self.is_slice(at.0) {
                    return Err(format!("a store into slice `%{}`", self.arrays[at.0].0));
                }
                if self.arrays[at.0].3.is_some() {
                    return Err(format!(
                        "a store into constant global {}",
                        self.arrays[at.0].0
                    ));
                }
                let (ty, v) = ps[0].trim().split_once(' ').ok_or("store operand")?;
                let w = self.fixed_access(at, ty)?;
                self.fixed.push(at.0);
                self.stores.push((at, w, arg(v.trim(), w)?));
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// A store `v` (`iN %v`) through pointer `at` at a run-time index
    /// (#387, [`crate::llvm_store`]): one width per array and steps of it,
    /// never into a constant global.
    fn store_at(&mut self, v: &str, at: (usize, u32, u32, Arg, u32)) -> Result<bool, String> {
        let a = at.0;
        if self.is_slice(a) && !self.mutable_slices.contains(&a) {
            return Err(format!("a store into slice `%{}`", self.arrays[a].0));
        }
        if self.arrays[a].3.is_some() {
            return Err(format!("a store into constant global {}", self.arrays[a].0));
        }
        let (ty, v) = v.trim().split_once(' ').ok_or("store operand")?;
        let w = self.access((a, at.1), ty)?;
        self.access = Some(crate::llvm_store::ins(at, ty, w, v)?);
        self.indexed.push(a);
        if !self.written.contains(&a) {
            self.written.push(a);
        }
        Ok(true)
    }

    /// Does the current block store?
    pub(crate) fn storing(&self) -> bool {
        !self.stores.is_empty()
    }

    /// The current block's stores, at its return: the result words and
    /// their widths, in word order.
    pub(crate) fn ret(&mut self) -> Result<(Vec<Arg>, Vec<u32>), String> {
        let mut st = std::mem::take(&mut self.stores);
        st.sort_by_key(|(at, ..)| *at);
        let words: Vec<(usize, u32, u32)> = st.iter().map(|(at, w, _)| (at.0, at.1, *w)).collect();
        if words
            .windows(2)
            .any(|p| (p[0].0, p[0].1) == (p[1].0, p[1].1))
        {
            return Err("a word stored twice".to_string());
        }
        if *self.stored.get_or_insert_with(|| words.clone()) != words {
            return Err("two returns store different words".to_string());
        }
        Ok(st.into_iter().map(|(_, w, v)| (v, w)).unzip())
    }

    /// The memory and the parameters of the touched words; `None` with no
    /// array.
    pub(crate) fn end(self) -> Result<Option<(Memory, Vec<Param>)>, String> {
        if self.arrays.is_empty() {
            return Ok(None);
        }
        let mut base = 0u32;
        let mut arrays = Vec::new();
        for (name, bytes, w, init) in &self.arrays {
            let width = w.unwrap_or(32);
            let a = Array {
                name: name.clone(),
                bytes: *bytes,
                width,
                base,
                init: init.as_ref().map(|b| crate::llvm_table::words(b, width)),
                shadow: None,
                history: None,
                slice: self.slices.iter().any(|s| s.ptr == *name),
            };
            let slots = a.slot_len().ok_or("data memory reaches 2^32 words")?;
            base = base
                .checked_add(slots)
                .ok_or("data memory reaches 2^32 words")?;
            arrays.push(a);
        }
        let base = crate::llvm_store::shadows(&mut arrays, &self.written, &self.fixed, base)?;
        let mut stored = self.stored.unwrap_or_default();
        crate::llvm_store::words(&arrays, &mut stored);
        let scalar = |a: &usize| self.indexed.contains(a) && arrays[*a].shadow.is_none();
        if let Some((a, _, _)) = stored.iter().find(|(a, _, _)| scalar(a)) {
            return Err(format!(
                "a run-time index into `{}`, which the function stores",
                arrays[*a].name
            ));
        }
        let mut touched: Vec<((usize, u32), u32, String)> = self.loads;
        for &(a, off, w) in &stored {
            if !touched.iter().any(|(l, ..)| *l == (a, off)) {
                let ar = &arrays[a];
                touched.push(((a, off), w, format!("{}@{off}", ar.name)));
            }
        }
        touched.sort_by_key(|(at, ..)| *at);
        let params = touched
            .iter()
            .map(|(_, w, n)| Param {
                name: n.clone(),
                width: *w,
                noundef: true,
                range: None,
            })
            .collect();
        let words = touched
            .iter()
            .map(|(at, w, _)| Word {
                array: at.0,
                index: at.1 / (arrays[at.0].width / 8),
                width: *w,
                stored: stored.iter().any(|&(sa, soff, _)| (sa, soff) == *at),
            })
            .collect();
        Ok(Some((
            Memory {
                arrays,
                words,
                msize: base,
                indexed: !self.indexed.is_empty(),
            },
            params,
        )))
    }
}
