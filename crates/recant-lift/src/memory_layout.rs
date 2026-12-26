//! The lifter's table of arrays, touched words, and data-memory layout
//! (#360, #361, #387), called by [`crate::parse`] and [`crate::parse_ret`]
//! through [`Reading::ret`] and [`Reading::finish`].
//!
//! Each returning block stores the same words, each once (`Reading::ret`).
//! `Reading::finish` assigns each array's base word in the data memory,
//! places shadows (`crate::store`), checks that no run-time-indexed array
//! is stored without a shadow and no word is loaded twice (a load of a
//! word loaded before, and not yet stored, is read as the first load:
//! [`Reading::reload`]), and orders the touched words by array and byte
//! offset.

use crate::error::Error;
use crate::llvm::Operand;
use crate::memory::{Array, Memory, Read, Reading, Store, Word};
use crate::parse::Reader;
use std::borrow::Cow;

impl<'a> Reading<'a> {
    /// A load `name` of word `(a, off, w)` loaded before, in a function
    /// the trip fold merged: `true` when it was, and later lines read the
    /// first load's name for `name` (the caller has refused a load after
    /// the word's store).
    pub(crate) fn reload(&mut self, name: &str, (a, off, w): (usize, u32, u32)) -> bool {
        let allow = self.folded
            || (self.copied && name.starts_with("memcpy.") && self.readonly_arrays.contains(&a));
        let mut loads = self.loads.iter().filter(|_| allow);
        let first = loads.find(|l| (l.0, l.1, l.2) == (a, off, w));
        let Some(first) = first.map(|l| l.3.clone()) else {
            return false;
        };
        let plain = first
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"$._-".contains(&c));
        let text = if plain {
            format!("%{first}")
        } else {
            format!("%\"{first}\"")
        };
        self.reloads.insert(name.to_string(), text);
        true
    }

    /// Instruction text `s` as the reader reads it: each word loaded
    /// again read as its first load ([`Reading::reload`]).
    pub(crate) fn reread<'s>(&self, s: &'s str) -> Cow<'s, str> {
        match self.reloads.is_empty() {
            true => Cow::Borrowed(s),
            false => Cow::Owned(crate::line::renamed(s, &self.reloads)),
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
        let words: Vec<(usize, u32, u32)> =
            st.iter().map(|(a, off, w, ..)| (*a, *off, *w)).collect();
        if words
            .windows(2)
            .any(|p| (p[0].0, p[0].1) == (p[1].0, p[1].1))
        {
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
                history: None,
                slice: self.slices().iter().any(|s| s.ptr == *param),
            };
            let slots = a
                .slot_len()
                .ok_or_else(|| r.unsupported(0, "data memory reaches 2^32 words".into()))?;
            base = base
                .checked_add(slots)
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
        if r.counted
            && arrays
                .iter()
                .filter(|a| a.shadow.is_some())
                .map(|a| u64::from(a.len()))
                .sum::<u64>()
                > crate::embed::MAX_UNROLLED as u64
        {
            return Err(r.unsupported(
                0,
                "counted store shadows exceed the unrolling budget".into(),
            ));
        }
        crate::store::words(&arrays, &mut stored);
        for (a, _, _) in stored
            .iter()
            .filter(|(a, _, _)| arrays[*a].shadow.is_none())
        {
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
            let is_stored = stored.iter().any(|&(sa, soff, _)| (sa, soff) == (*a, *off));
            touched.push((*a, *off, *w, name.clone(), is_stored));
        }
        for &(a, off, w) in &stored {
            if !touched.iter().any(|t| (t.0, t.1) == (a, off)) {
                touched.push((a, off, w, format!("{}@{off}", arrays[a].param), true));
            }
        }
        touched.sort_by_key(|t| (t.0, t.1));
        let params = touched.iter().map(|t| (t.3.clone(), t.2)).collect();
        let words = touched
            .into_iter()
            .map(|(array, off, w, name, stored)| Word {
                array,
                index: off / (arrays[array].width / 8),
                width: w,
                name,
                stored,
            })
            .collect();
        Ok(Some((Memory { arrays, words }, params)))
    }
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

    /// Largest padded slot count reserved for a placed slice (#773).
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
