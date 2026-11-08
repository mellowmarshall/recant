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
//! **The accesses read.** A pointer into such an array is the parameter
//! or `getelementptr [inbounds] [nuw] i8, ptr %q, i64 K` (or `[S x i8]`,
//! stride `S`) from one, `K` a constant; any other index is refused. A
//! `load iN` or `store iN` through it must be of one width per array,
//! aligned to its size and inside the array (`offset + N / 8 <= bytes`),
//! else refused. Its word is the element `offset / (N / 8)`.
//!
//! **The words as values.** Each word is loaded at most once, no load of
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
//! and functions sharing an array must agree on the width),
//! with no gap; `msize` is the sum of their lengths.

use crate::llvm_ir::{Arg, Param, arg, split_top, width};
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
}

/// A word the function touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Its array, an index of [`Memory::arrays`].
    pub array: usize,
    /// Its element.
    pub index: u32,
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
}

impl Memory {
    /// The data word of word `w`.
    pub fn address(&self, w: &Word) -> u32 {
        self.arrays[w.array].base + w.index
    }
}

/// The reading of a function's memory, line by line.
#[derive(Debug, Default)]
pub(crate) struct Reader {
    /// Name, bytes and width (once accessed) of each array.
    arrays: Vec<(String, u32, Option<u32>)>,
    /// Each pointer: array and byte offset.
    ptrs: HashMap<String, (usize, u32)>,
    /// Each load: the word (array, offset), its width and its name.
    loads: Vec<((usize, u32), u32, String)>,
    /// The current block's stores: word, width, value.
    stores: Vec<((usize, u32), u32, Arg)>,
    /// The words the returning blocks store.
    stored: Option<Vec<(usize, u32)>>,
}

impl Reader {
    /// Parameter `p` as an array (`true`), or no pointer (`false`).
    pub(crate) fn param(&mut self, p: &str) -> Result<bool, String> {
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
                self.ptrs.insert(name.clone(), (self.arrays.len(), 0));
                self.arrays.push((name, b, None));
                Ok(true)
            }
            _ => Err(format!(
                "pointer parameter `%{name}` is not `noalias` with `dereferenceable`"
            )),
        }
    }

    fn pointer(&self, t: &str) -> Option<(usize, u32)> {
        let n = t.trim().strip_prefix("ptr ")?.trim().strip_prefix('%')?;
        self.ptrs.get(n.trim_matches('"')).copied()
    }

    /// The width of an access to word `at` of `iN`: one per array, aligned,
    /// inside it.
    fn access(&mut self, at: (usize, u32), ty: &str) -> Result<u32, String> {
        let w = width(ty)?;
        let (name, bytes, had) = &mut self.arrays[at.0];
        let size = w / 8;
        if w < 8 || *had.get_or_insert(w) != w {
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

    /// Line `name = op tail` as a pointer or an access (`true`).
    pub(crate) fn line(
        &mut self,
        name: Option<&str>,
        op: &str,
        tail: &str,
    ) -> Result<bool, String> {
        match op {
            "getelementptr" => {
                let ps = split_top(tail);
                let Some(at) = ps.get(1).and_then(|p| self.pointer(p)) else {
                    return Ok(false);
                };
                let ty = ps[0].split_whitespace().last().unwrap_or_default();
                let stride = match ty {
                    "i8" => Some(1),
                    _ => ps[0]
                        .rsplit_once('[')
                        .and_then(|(_, t)| t.strip_suffix(" x i8]"))
                        .and_then(|s| s.trim().parse::<u32>().ok()),
                };
                let k = ps
                    .get(2)
                    .and_then(|k| k.trim().strip_prefix("i64 "))
                    .and_then(|k| k.trim().parse::<u32>().ok());
                match (ps.len(), stride, k, name) {
                    (3, Some(s), Some(k), Some(n)) => {
                        let off =
                            s.checked_mul(k)
                                .and_then(|d| at.1.checked_add(d))
                                .ok_or(format!(
                                    "a pointer into array `{}` at 2^32 bytes or more",
                                    ps[1]
                                ))?;
                        self.ptrs.insert(n.to_string(), (at.0, off));
                        Ok(true)
                    }
                    _ => Err(format!(
                        "a pointer into array `{}` this reading does not take (a run-time index?)",
                        ps[1]
                    )),
                }
            }
            "load" => {
                let ps = split_top(tail);
                let Some(at) = ps.get(1).and_then(|p| self.pointer(p)) else {
                    return Ok(false);
                };
                let w = self.access(at, ps[0].trim())?;
                let n = name.ok_or("a load of no value")?;
                if self.stores.iter().any(|(s, ..)| *s == at) {
                    return Err("a load of a word after its store".to_string());
                }
                if self.loads.iter().any(|(l, ..)| *l == at) {
                    return Err("a word loaded twice".to_string());
                }
                self.loads.push((at, w, n.to_string()));
                Ok(true)
            }
            "store" => {
                let ps = split_top(tail);
                let Some(at) = ps.get(1).and_then(|p| self.pointer(p)) else {
                    return Ok(false);
                };
                let (ty, v) = ps[0].trim().split_once(' ').ok_or("store operand")?;
                let w = self.access(at, ty)?;
                self.stores.push((at, w, arg(v.trim(), w)?));
                Ok(true)
            }
            _ => Ok(false),
        }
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
        let words: Vec<(usize, u32)> = st.iter().map(|(at, ..)| *at).collect();
        if words.windows(2).any(|p| p[0] == p[1]) {
            return Err("a word stored twice".to_string());
        }
        if *self.stored.get_or_insert_with(|| words.clone()) != words {
            return Err("two returns store different words".to_string());
        }
        Ok(st.into_iter().map(|(_, w, v)| (v, w)).unzip())
    }

    /// The memory and the parameters of the touched words; `None` with no
    /// array.
    pub(crate) fn end(self) -> Option<(Memory, Vec<Param>)> {
        if self.arrays.is_empty() {
            return None;
        }
        let mut base = 0;
        let arrays: Vec<Array> = self
            .arrays
            .iter()
            .map(|(name, bytes, w)| {
                let a = Array {
                    name: name.clone(),
                    bytes: *bytes,
                    width: w.unwrap_or(32),
                    base,
                };
                base += bytes / (a.width / 8);
                a
            })
            .collect();
        let stored = self.stored.unwrap_or_default();
        let mut touched: Vec<((usize, u32), u32, String)> = self.loads;
        for at in &stored {
            if !touched.iter().any(|(l, ..)| l == at) {
                let a = &arrays[at.0];
                touched.push((*at, a.width, format!("{}@{}", a.name, at.1)));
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
                index: at.1 / (w / 8),
                stored: stored.contains(at),
            })
            .collect();
        Some((
            Memory {
                arrays,
                words,
                msize: base,
            },
            params,
        ))
    }
}
