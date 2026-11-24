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
//!   refused). Any other offset is refused by name, as before.
//! - **A store** `store i32 V, ptr %p` of a 32-bit word at a byte that is a
//!   multiple of 4 strictly inside the array sets that word to `V`.
//! - **A load** `%v = load i32, ptr %p` of such a word reads it: the line
//!   is dropped and every later line reads `V` (the stored operand, or 0)
//!   in place of `%v`. A load of a word nothing has set (or that a
//!   lifetime marker unset) is refused by name, so no claim reads `undef`.
//!
//! The lines of a block run in order, and every block label unsets the
//! words (`crate::local`, #766), so each load reads the last word set
//! before it in its block, as LLVM's memory does. Any other access of
//! another width stays a use, refused as before.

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
    fn operand_of(&self, t: &str) -> String {
        let tok = t.split_whitespace().last().unwrap_or_default();
        match crate::line::operand(tok) {
            Some(('%', n)) => self.forward.get(&n).cloned().unwrap_or_else(|| tok.into()),
            _ => tok.into(),
        }
    }

    /// `%v = getelementptr ...` `ps` into a local (the module docs).
    pub(crate) fn gep(&mut self, v: String, ps: &[&str]) -> Result<(), Fail> {
        let (l, off) = self.at(ps[1]).unwrap_or_default();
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
        let at = stride
            .zip(k)
            .filter(|_| ps.len() == 3)
            .and_then(|(s, k)| s.checked_mul(k))
            .and_then(|d| d.checked_add(i64::from(off)))
            .filter(|e| (0..=i64::from(self.locals[l].bytes)).contains(e));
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
            self.locals[l].words.insert(off + 4 * k, "0".into());
        }
        Ok(())
    }

    /// `store ...` `ps` into a local: `true` when it sets a word (`i32`).
    pub(crate) fn store(&mut self, ps: &[&str]) -> Result<bool, Fail> {
        let at = self.at(ps[1]).unwrap_or_default();
        let named = crate::line::names(ps[0]).unwrap_or_default();
        let value_local = named
            .iter()
            .any(|(s, n)| *s == '%' && self.ptrs.contains_key(n));
        if !ps[0].starts_with("i32 ") || value_local || ps.len() != 3 {
            return Ok(false);
        }
        let off = self.word_at(at, "a store")?;
        let v = self.operand_of(ps[0]);
        self.locals[at.0].words.insert(off, v);
        self.touched_word = true;
        Ok(true)
    }

    /// `%v = load ...` `ps` from a local: `true` when it reads a word
    /// (`i32`), which every later line reads in place of `%v`.
    pub(crate) fn load(&mut self, v: &str, ps: &[&str]) -> Result<bool, Fail> {
        let at = self.at(ps[1]).unwrap_or_default();
        if ps[0] != "i32" || ps.len() != 3 {
            return Ok(false);
        }
        let off = self.word_at(at, "a load")?;
        let word = self.locals[at.0].words.get(&off).cloned();
        let word = word.ok_or((
            Some(at.0),
            format!("a load of byte {off} before a store or a fill sets it"),
        ))?;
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
