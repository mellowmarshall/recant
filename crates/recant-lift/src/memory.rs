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
//! **Coverage.** In a function with an array, any `zext` or `sext` to
//! `i64` is refused as a run-time index (rustc widens an index so); one
//! that is not an index is refused with it, by the same name.

use crate::error::Error;
use crate::llvm::Operand;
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
    /// The data memory's size: every array's words.
    pub fn msize(&self) -> u32 {
        self.arrays.iter().map(Array::len).sum()
    }

    /// The data word of `w`.
    pub fn address(&self, w: &Word) -> u32 {
        self.arrays[w.array].base + w.index
    }
}

/// A store of the block being read: array, byte offset, width, word, line.
pub(crate) type Store = (usize, u32, u32, Operand, usize);

/// The memory of a function, and the input parameters of its words.
pub(crate) type Read = (Memory, Vec<(String, u32)>);

/// The memory reading of a function, as its lines are read.
#[derive(Debug, Default)]
pub(crate) struct Reading {
    /// The arrays, in parameter order (widths set by the first access).
    arrays: Vec<(String, u32, Option<u32>)>,
    /// Each pointer into an array: the array and the byte offset.
    ptrs: HashMap<String, (usize, u32)>,
    /// Each load: array, offset, width, value, line.
    loads: Vec<(usize, u32, u32, String, usize)>,
    /// The words stored by the blocks that return, once one returned.
    stored: Option<Vec<(usize, u32)>>,
    /// The first pointer parameter refused.
    refused: Option<Error>,
}

impl Reading {
    /// Parameter `p` (its text) as an array: `None` when it is no pointer.
    pub(crate) fn param(&mut self, r: &Reader, line: usize, p: &str) -> Result<bool, Error> {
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
            // refused before the body is read (`Reading::refusal`): its
            // accesses would read as no access at all
            self.refused.get_or_insert(r.unsupported(
                line,
                format!("a pointer parameter `%{name}` that is not `noalias` and `dereferenceable` (an array no other pointer reaches)"),
            ));
            return Ok(true);
        };
        self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
        self.arrays.push((name, bytes, None));
        Ok(true)
    }

    /// The refusal of a pointer parameter, if one was refused: the reader
    /// gives it before reading the body.
    pub(crate) fn refusal(&mut self) -> Option<Error> {
        self.refused.take()
    }

    /// The array and byte offset of pointer operand `p` (`ptr %q`), if it
    /// points into an array.
    fn ptr(&self, p: &str) -> Option<(usize, u32)> {
        let q = p.strip_prefix("ptr")?.trim().strip_prefix('%')?;
        self.ptrs.get(q.trim_matches('"')).copied()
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
        let (name, bytes, width) = &mut self.arrays[a];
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

    /// Instruction `s` of block `stores`' block as a pointer or memory
    /// access: `true` when it is one.
    pub(crate) fn line(
        &mut self,
        r: &Reader,
        line: usize,
        s: &str,
        stores: &mut Vec<Store>,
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
                let Some((a, off)) = self.ptr(base) else {
                    return Ok(false);
                };
                let stride = match *ty {
                    "i8" => Some(1),
                    t => t
                        .strip_prefix('[')
                        .and_then(|t| t.strip_suffix(" x i8]"))
                        .and_then(|n| n.trim().parse::<u32>().ok()),
                };
                let k = k.strip_prefix("i64 ").and_then(|k| k.trim().parse::<u32>().ok());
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
                let Some(at) = self.ptr(p) else {
                    return Ok(false);
                };
                if stores.iter().any(|st| (st.0, st.1) == at) {
                    return Err(r.unsupported(line, "a load of a word after its store".into()));
                }
                let w = r.ty(line, Some(ty))?;
                self.element(r, line, at, w)?;
                self.loads.push((at.0, at.1, w, name, line));
                Ok(true)
            }
            "store" => {
                let ps = parts(rest);
                let [v, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                let Some(at) = self.ptr(p) else {
                    return Ok(false);
                };
                let (w, v) = r.typed(line, v)?;
                self.element(r, line, at, w)?;
                stores.push((at.0, at.1, w, v, line));
                Ok(true)
            }
            // a word widened to an `i64` index: arrays take constant
            // indices only, so it can only be a run-time index
            "zext" | "sext" if !self.arrays.is_empty() && rest.trim_end().ends_with(" to i64") => Err(r.unsupported(
                line,
                format!("a run-time index into an array (`%{name}`, widened to `i64`): the lifter bounds constant indices only"),
            )),
            _ => Ok(false),
        }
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
        let mut base = 0;
        for (param, bytes, width) in &self.arrays {
            let a = Array {
                param: param.clone(),
                bytes: *bytes,
                width: width.unwrap_or(32),
                base,
            };
            base += a.len();
            arrays.push(a);
        }
        let stored = self.stored.unwrap_or_default();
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
            .map(|(a, off, w, name, stored)| Word {
                array: a,
                index: off / (w / 8),
                name,
                stored,
            })
            .collect();
        Ok(Some((Memory { arrays, words }, params)))
    }
}
