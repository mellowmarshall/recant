//! A local array's words set and read one at a time (#722, after
//! [`crate::trip_fold`]): `sha256::compress`'s message schedule `%w`.
//!
//! - **A fill** `call void @llvm.memset.p0.i32(ptr ... %a, i8 0, i32 N,
//!   i1 false)` (`.i64` on x86-64) sets the `N / 4` words it covers to the
//!   constant 0. A fill byte other than 0, a length that is not whole
//!   32-bit words, or one past the array is refused by name.
//! - **A pointer** into the array: `getelementptr [inbounds nuw] i8|[S x
//!   i8], ptr %q, IX K` with `K` a constant, the byte `off + S K` inside
//!   the array or at its end (rustc's `%w` at `[4 x i8] 16`, then `i8
//!   -64`: no flags, so a negative `K` is no poison; with `nuw` it is, and
//!   refused). With no flags the byte may also lie past the end (#998:
//!   `poly1305::mul_mod`'s `[8 x i8] 6`, then `i8 -40`): LLVM's pointer
//!   arithmetic without `inbounds` is no poison, and every access through
//!   such a pointer is checked inside the array as before. Any other
//!   offset is refused by name, as before.
//! - **A store** `store i32 V, ptr %p` of a 32-bit word at a byte that is a
//!   multiple of 4 strictly inside the array sets that word to `V`.
//! - **A load** `%v = load i32, ptr %p` of such a word reads it: the line
//!   is dropped and every later line reads `V` (the stored operand, or 0)
//!   in place of `%v`. A load of a word nothing has set (or that a
//!   lifetime marker unset) is refused by name, so no claim reads `undef`.
//! - **A 64-bit word** (#998, `poly1305::mul_mod`'s `%t`): `store i64 V`
//!   at a byte that is a multiple of 4 with 8 bytes inside sets it (and
//!   unsets every 32-bit or 64-bit word it overlaps); `load i64` there
//!   reads `V`, or 0 when a fill set both of its 32-bit words; a copy out
//!   of it moves `V` as one `store i64` (both of its words in the copy).
//!   Any other mix of widths (a 32-bit load of half of a 64-bit word, a
//!   64-bit load of a stored pair of 32-bit words) is refused by name.
//!
//! The lines of a block run in order, so each load reads the last word set
//! before it in its block, as LLVM's memory does, or, when its block set
//! none, the word on the block's entry (`crate::local_region`, #1017). Any
//! other access of another width stays a use, refused as before.

use crate::local::{Fail, Pass};

impl Pass {
    /// The byte a word access of local `l` at `off` reads: aligned, inside.
    fn word_at(&mut self, (l, off): (usize, u32), what: &str) -> Result<u32, Fail> {
        let bytes = self.locals[l].bytes;
        if !off.is_multiple_of(4) || off.checked_add(4).is_none_or(|end| end > bytes) {
            return Err((Some(l), format!("{what} at byte {off} of {bytes}")));
        }
        Ok(off)
    }

    /// The operand text `t` (`iN v`) reads: a forwarded load's operand
    /// for a forwarded load, else its value token.
    pub(crate) fn operand_of(&self, t: &str) -> String {
        let tok = t.split_whitespace().last().unwrap_or_default();
        match crate::line::operand(tok) {
            Some(('%', n)) => self.forward.get(&n).cloned().unwrap_or_else(|| tok.into()),
            _ => tok.into(),
        }
    }

    /// `%v = getelementptr ...` `ps` into a local (the module docs).
    pub(crate) fn gep(&mut self, v: String, ps: &[&str]) -> Result<(), Fail> {
        let (l, off) = self.at(ps[1]).unwrap_or_default();
        if self.locals[l].cell {
            return self.cell_gep(v, ps);
        }
        let nuw = ps[0].starts_with("inbounds nuw ");
        let ty = ps[0].strip_prefix("inbounds nuw ").unwrap_or(ps[0]);
        let stride = match ty {
            "i8" => Some(1i64),
            t => t
                .strip_prefix('[')
                .and_then(|t| t.strip_suffix(" x i8]"))
                .and_then(|s| s.trim().parse::<i64>().ok()),
        };
        let k = ps
            .get(2)
            .and_then(|k| self.target.after_index(k))
            .and_then(|k| k.trim().parse::<i64>().ok())
            .filter(|k| !nuw || *k >= 0);
        let end = match ps[0].starts_with("inbounds ") {
            true => i64::from(self.locals[l].bytes),
            false => i64::from(u32::MAX),
        };
        let at = stride
            .zip(k)
            .filter(|_| ps.len() == 3)
            .and_then(|(s, k)| s.checked_mul(k))
            .and_then(|d| d.checked_add(i64::from(off)))
            .filter(|e| (0..=end).contains(e));
        match at {
            Some(e) => {
                self.ptrs.insert(v, (l, e as u32));
                Ok(())
            }
            None => Err((
                Some(l),
                format!("a pointer `%{v}` at a run-time or outside offset"),
            )),
        }
    }

    /// A fill `args` (`ptr ... %a, i8 B, IX N, i1 false`) of local `at`.
    pub(crate) fn fill(&mut self, (l, off): (usize, u32), args: &[&str]) -> Result<(), Fail> {
        // a fill met, taken or refused: no #503 shape has one (`local`)
        self.touched_word = true;
        if self.locals[l].cell {
            return self.cell_fill((l, off), args);
        }
        let bytes = self.locals[l].bytes;
        let byte = args.get(1).and_then(|t| t.strip_prefix("i8 "));
        let len = args
            .get(2)
            .and_then(|t| self.target.after_index(t))
            .and_then(|t| t.trim().parse::<u32>().ok());
        let (Some(byte), Some(len), 4) = (byte, len, args.len()) else {
            return Err((Some(l), "a fill of no constant byte and length".into()));
        };
        if byte.trim() != "0" {
            return Err((Some(l), format!("a fill of byte {}, not 0", byte.trim())));
        }
        if !len.is_multiple_of(4) || !off.is_multiple_of(4) {
            let why = format!("a fill of {len} bytes at byte {off}, not whole 32-bit words");
            return Err((Some(l), why));
        }
        if off.checked_add(len).is_none_or(|end| end > bytes) {
            let why = format!("a fill of {len} bytes at byte {off} past its {bytes} bytes");
            return Err((Some(l), why));
        }
        for k in 0..len / 4 {
            self.set_word(l, off + 4 * k, "0".into());
        }
        Ok(())
    }

    /// Word `at` of local `l` set to the 32-bit `v`.
    pub(crate) fn set_word(&mut self, l: usize, at: u32, v: String) {
        self.set(l, at, 4);
        self.locals[l].words.insert(at, v);
    }

    /// The 64-bit word `at` of local `l` set to `v`.
    pub(crate) fn set_wide(&mut self, l: usize, at: u32, v: String) {
        self.set(l, at, 8);
        self.locals[l].wide.insert(at, v);
    }

    /// Unset every word of local `l` that `size` bytes at `off` overlap.
    fn set(&mut self, l: usize, off: u32, size: u32) {
        let local = &mut self.locals[l];
        local.touched.push((off, size));
        local.words.retain(|w, _| *w + 4 <= off || *w >= off + size);
        local.wide.retain(|w, _| *w + 8 <= off || *w >= off + size);
    }

    /// The 64-bit word of local `l` at byte `off` (8 bytes inside, at a
    /// multiple of 4) a load reads: its `i64`, or 0 when a fill set both
    /// of its 32-bit words.
    pub(crate) fn wide_at(&mut self, l: usize, off: u32, what: &str) -> Result<String, Fail> {
        let local = &self.locals[l];
        let bytes = local.bytes;
        if !off.is_multiple_of(4) || off.checked_add(8).is_none_or(|end| end > bytes) {
            return Err((
                Some(l),
                format!("{what} of 64 bits at byte {off} of {bytes}"),
            ));
        }
        if let Some(v) = local.wide.get(&off) {
            return Ok(v.clone());
        }
        let zero = |w: u32| local.words.get(&w).is_some_and(|v| v == "0");
        if zero(off) && zero(off + 4) {
            return Ok("0".into());
        }
        let why =
            format!("{what} of 64 bits at byte {off} before a 64-bit store or a fill sets it");
        let unset = |w: u32| !local.words.contains_key(&w);
        match what == "a load" && unset(off) && unset(off + 4) {
            true => self.inherited(l, off, crate::local_region::Kind::Wide, why),
            false => Err((Some(l), why)),
        }
    }

    /// `store ...` `ps` into a local: `true` when it sets a word (`i32`).
    pub(crate) fn store(&mut self, ps: &[&str]) -> Result<bool, Fail> {
        let at = self.at(ps[1]).unwrap_or_default();
        if self.locals[at.0].cell {
            return self.cell_store(at, ps);
        }
        let named = crate::line::names(ps[0]).unwrap_or_default();
        let value_local = named
            .iter()
            .any(|(s, n)| *s == '%' && self.ptrs.contains_key(n));
        if ps[0].starts_with("i64 ") && !value_local && ps.len() == 3 {
            let (l, off) = at;
            let bytes = self.locals[l].bytes;
            if !off.is_multiple_of(4) || off.checked_add(8).is_none_or(|end| end > bytes) {
                return Err((
                    Some(l),
                    format!("a store of 64 bits at byte {off} of {bytes}"),
                ));
            }
            let v = self.operand_of(ps[0]);
            self.set_wide(l, off, v);
            self.touched_word = true;
            return Ok(true);
        }
        if !ps[0].starts_with("i32 ") || value_local || ps.len() != 3 {
            return Ok(false);
        }
        let off = self.word_at(at, "a store")?;
        let v = self.operand_of(ps[0]);
        self.set_word(at.0, off, v);
        self.touched_word = true;
        Ok(true)
    }

    /// `%v = load ...` `ps` from a local: `true` when it reads a word
    /// (`i32`), which every later line reads in place of `%v`.
    pub(crate) fn load(&mut self, n: usize, v: &str, ps: &[&str]) -> Result<bool, Fail> {
        let at = self.at(ps[1]).unwrap_or_default();
        if self.locals[at.0].cell {
            return self.cell_load(n, v, at, ps);
        }
        if ps[0] == "i64" && ps.len() == 3 {
            let word = self.wide_at(at.0, at.1, "a load")?;
            self.forward.insert(v.to_string(), word);
            self.touched_word = true;
            return Ok(true);
        }
        if ps[0] != "i32" || ps.len() != 3 {
            return Ok(false);
        }
        let off = self.word_at(at, "a load")?;
        let word = match self.locals[at.0].words.get(&off).cloned() {
            Some(w) => w,
            None => {
                let why = format!("a load of byte {off} before a store or a fill sets it");
                self.inherited(at.0, off, crate::local_region::Kind::Word, why)?
            }
        };
        self.forward.insert(v.to_string(), word);
        self.touched_word = true;
        Ok(true)
    }

    /// The pass's lines, each forwarded load read as its operand.
    pub(crate) fn forwarded(&self) -> Vec<(usize, String)> {
        if self.forward.is_empty() {
            return self.out.clone();
        }
        self.out
            .iter()
            .map(|(n, raw)| (*n, crate::line::renamed(raw, &self.forward)))
            .collect()
    }
}
