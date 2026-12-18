//! Access width validation and run-time store decoding (including 8-byte
//! `&mut [i64]` slices in two-word mode) for [`crate::llvm_mem::Reader`].

use crate::llvm_ir::{Arg, width, width_with};
use crate::llvm_mem::Reader;

impl<'a> Reader<'a> {
    pub(crate) fn record_slice_load(&mut self, a: usize, ty: &str) -> Result<u32, String> {
        if self.wide_slices.contains(&a) {
            return Err(format!("a load of 8-byte slice `%{}`", self.arrays[a].0));
        }
        let w = self.access((a, 0), ty)?;
        self.indexed.push(a);
        Ok(w)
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
    pub(super) fn fixed_access(&mut self, at: (usize, u32), ty: &str) -> Result<u32, String> {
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

    /// A store `v` (`iN %v`) through pointer `at` at a run-time index
    /// (#387, [`crate::llvm_store`]): one width per array and steps of it,
    /// never into a constant global.
    pub(super) fn store_at(
        &mut self,
        v: &str,
        at: (usize, u32, u32, Arg, u32),
    ) -> Result<bool, String> {
        let a = at.0;
        if self.is_slice(a) && !self.mutable_slices.contains(&a) {
            return Err(format!("a store into slice `%{}`", self.arrays[a].0));
        }
        if self.arrays[a].3.is_some() {
            return Err(format!("a store into constant global {}", self.arrays[a].0));
        }
        let (ty, v) = v.trim().split_once(' ').ok_or("store operand")?;
        if self.wide_slices.contains(&a) {
            if !self.allow_64 || ty != "i64" || at.1 != 0 || at.2 != 8 || at.4 != 32 {
                return Err(format!(
                    "a run-time store `{ty}` into 8-byte slice `%{}` at offset {} and step {}",
                    self.arrays[a].0, at.1, at.2
                ));
            }
            self.access = Some(crate::llvm_store::ins(at, ty, 64, v)?);
            self.indexed.push(a);
            if !self.written.contains(&a) {
                self.written.push(a);
            }
            return Ok(true);
        }
        let w = self.access((a, at.1), ty)?;
        self.access = Some(crate::llvm_store::ins(at, ty, w, v)?);
        self.indexed.push(a);
        if !self.written.contains(&a) {
            self.written.push(a);
        }
        Ok(true)
    }
}
