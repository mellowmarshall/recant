//! Access width checks, slice load/store recording, and two-word `store i64`
//! lowering on 8-byte `&mut [i64]` slices for [`crate::memory::Reading`].

use crate::error::Error;
use crate::llvm::{Bin, Inst, Op, Operand};
use crate::memory::Reading;
use crate::memory_index::Indexed;
use crate::parse::Reader;

impl<'a> Reading<'a> {
    pub(crate) fn record_slice_load(
        &mut self,
        r: &Reader,
        line: usize,
        a: usize,
        w: u32,
    ) -> Result<(), Error> {
        if self.wide_slices.contains(&a) {
            return Err(r.unsupported(
                line,
                format!("a load of 8-byte slice `%{}`", self.arrays[a].0),
            ));
        }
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
        if self.wide_slices.contains(&a) {
            return Err(r.unsupported(
                line,
                format!(
                    "a narrow `i{w}` store into 8-byte slice `%{}`",
                    self.arrays[a].0
                ),
            ));
        }
        self.element(r, line, (a, 0), w)?;
        self.written.push((a, line));
        Ok(())
    }

    pub(crate) fn store_slice(&self, r: &Reader, line: usize, a: usize) -> Error {
        let msg = format!(
            "a store into slice `%{}`: only read-only `&[T]` slices are placed with a capacity",
            self.arrays[a].0
        );
        r.unsupported(line, msg)
    }

    /// The element of a uniform-width access of width `w` at `(a, off)`
    /// (run-time indexed arrays, slices, and constant global tables): the bound
    /// proven on constants, and the array's one width.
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
    pub(super) fn fixed_access(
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

    /// Parse a 64-bit store operand (`i64 %v` or `i64 K`) into `(lo, hi)` words.
    pub(super) fn wide_store_words(
        &self,
        r: &Reader,
        line: usize,
        v: &str,
    ) -> Result<(Operand, Operand), Error> {
        let Some(tok) = v.trim().strip_prefix("i64 ").map(str::trim) else {
            return Err(r.unsupported(line, format!("64-bit store operand `{v}`")));
        };
        if let Some(n) = tok.strip_prefix('%') {
            let n = n.trim_matches('"');
            Ok((
                Operand::Local(format!("{n}.lo")),
                Operand::Local(format!("{n}.hi")),
            ))
        } else if let Ok(u) = tok
            .parse::<i64>()
            .map(|k| k as u64)
            .or_else(|_| tok.parse::<u64>())
        {
            Ok((Operand::Const(u as u32), Operand::Const((u >> 32) as u32)))
        } else {
            Err(r.unsupported(line, format!("64-bit store operand `{v}`")))
        }
    }

    /// Lower a run-time `store i64` into an 8-byte `&mut [i64]` slice as
    /// `idx2 = shl idx, 1` plus paired 32-bit word stores at offsets `0` and `1`.
    pub(super) fn wide_slice_store(
        &mut self,
        r: &Reader,
        line: usize,
        v: &str,
        at: Indexed,
        insts: &mut Vec<Inst>,
    ) -> Result<(), Error> {
        let name = &self.arrays[at.array].0;
        if !r.two64 || !v.trim_start().starts_with("i64 ") {
            return Err(r.unsupported(
                line,
                format!("a store `{v}` into 8-byte slice `%{name}`: requires `store i64` in two-word mode"),
            ));
        }
        if at.stride != 8 || at.off != 0 || at.from != 32 {
            return Err(r.unsupported(
                line,
                format!(
                    "a `store i64` into 8-byte slice `%{name}` at offset {} and stride {}",
                    at.off, at.stride
                ),
            ));
        }
        let (lo, hi) = self.wide_store_words(r, line, v)?;
        self.written.push((at.array, line));
        let seq = self.wide_stores;
        self.wide_stores += 1;
        let idx2 = format!("{}.idx.{seq}", self.arrays[at.array].0);
        insts.push(Inst {
            name: idx2.clone(),
            width: 32,
            arg_width: 32,
            op: Op::Bin(Bin::Shl, at.x, Operand::Const(1)),
            line,
        });
        insts.push(Inst {
            name: format!("store@{line}.lo"),
            width: 32,
            arg_width: 32,
            op: Op::Store(at.array, 0, Operand::Local(idx2.clone()), lo),
            line,
        });
        insts.push(Inst {
            name: format!("store@{line}.hi"),
            width: 32,
            arg_width: 32,
            op: Op::Store(at.array, 1, Operand::Local(idx2), hi),
            line,
        });
        Ok(())
    }
}
