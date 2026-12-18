//! The checker's reading of `getelementptr` pointers and `zext` run-time
//! indexes (#361, #368, #511, #545), called by [`crate::llvm_mem`].
//!
//! A `getelementptr [inbounds] [nuw] T, ptr %q, iP %k` steps from a
//! constant-offset or run-time pointer `%q` by `T` (`i8` or `[S x i8]`):
//! a constant index shifts the byte offset; a run-time index records an
//! entry in `Reader::at_index` when `T` is a 1-, 2-, or 4-byte step and
//! `%k` is a run-time index. On x86-64 `%k` must be `zext [nneg] iK %x
//! to i64` read by a `getelementptr`; on a 32-bit target it is a `zext`
//! to `i32` whose every use is an index ([`crate::llvm_index_zext`]),
//! else the `i32` word itself.

use crate::llvm_index_zext::part_of_access;
use crate::llvm_ir::{Arg, arg, split_top, width};
use crate::llvm_mem::Reader;
use crate::llvm_target::Target;

impl<'a> Reader<'a> {
    /// The index type's text after it in operand `k` (`i64 4` as `4` on
    /// x86-64), if `k` is of that type.
    fn sized<'k>(&self, k: &'k str) -> Option<&'k str> {
        self.target?.sized(k)
    }

    /// The run-time index `%k` of a `getelementptr` and its width: on
    /// x86-64 a `zext` to `i64` read as one; on a 32-bit target a `zext`
    /// to `i32` read as one ([`crate::llvm_index_zext`], #545), else (#511)
    /// the word `%k` itself.
    fn index_of(&self, k: &str) -> Option<(Arg, u32)> {
        match (self.index.get(k), self.target.map(Target::bits)) {
            (None, Some(32)) => Some((Arg::Local(k.to_string()), 32)),
            (at, _) => at.cloned(),
        }
    }

    /// Is `%n` the index of a `getelementptr` of the module? Only such a
    /// `zext` to `i64` is read here; any other is left to the line reader,
    /// which refuses `i64`.
    fn gep_reads(&self, n: &str) -> bool {
        let want = format!("{} %{n}", self.target.map_or("", Target::usize_type));
        self.body
            .lines()
            .any(|l| l.contains(" getelementptr ") && split_top(l).iter().any(|t| t.trim() == want))
    }

    /// A `zext` line as a run-time index (`true`).
    pub(super) fn zext(&mut self, name: Option<&str>, tail: &str) -> Result<bool, String> {
        if !((tail.trim_end().ends_with(" to i64")
            && self.target.map(Target::bits) == Some(64)
            && name.is_some_and(|n| self.gep_reads(n)))
            || part_of_access(self.body, name, tail, self.target))
        {
            return Ok(false);
        }
        let (src, _) = tail.trim_end().rsplit_once(" to ").ok_or("zext type")?;
        let src = src.strip_prefix("nneg ").unwrap_or(src).trim();
        let (ty, v) = src.split_once(' ').ok_or("zext operand")?;
        let w = width(ty)?;
        let n = name.ok_or("a zext of no value")?;
        self.index.insert(n.to_string(), (arg(v.trim(), w)?, w));
        Ok(true)
    }

    /// A `getelementptr` line as a constant-offset or run-time pointer.
    pub(super) fn gep(&mut self, name: Option<&str>, tail: &str) -> Result<bool, String> {
        let ps = split_top(tail);
        let ty = ps
            .first()
            .and_then(|s| s.split_whitespace().last())
            .unwrap_or_default();
        let stride = match ty {
            "i8" => Some(1),
            _ => ps
                .first()
                .and_then(|s| s.rsplit_once('['))
                .and_then(|(_, t)| t.strip_suffix(" x i8]"))
                .and_then(|s| s.trim().parse::<u32>().ok()),
        };
        if let Some((a, off, step, idx, from)) = ps
            .get(1)
            .and_then(|p| p.trim().strip_prefix("ptr %"))
            .and_then(|q| self.at_index.get(q.trim_matches('"')).cloned())
        {
            let c = ps
                .get(2)
                .and_then(|k| self.sized(k))
                .and_then(|k| k.trim().parse::<u32>().ok());
            let off = match (ps.len(), stride, c, name) {
                (3, Some(s), Some(c), Some(_)) => s.checked_mul(c).and_then(|d| off.checked_add(d)),
                _ => None,
            }
            .ok_or_else(|| {
                format!(
                    "a pointer into array `{}` at two run-time indexes or 2^32 bytes",
                    ps[1]
                )
            })?;
            self.at_index.insert(
                name.unwrap_or_default().to_string(),
                (a, off, step, idx, from),
            );
            return Ok(true);
        }
        let Some(at) = (match ps.get(1) {
            Some(p) => self.pointer(p)?,
            None => None,
        }) else {
            return Ok(false);
        };
        let ix = ps
            .get(2)
            .and_then(|k| self.sized(k)?.strip_prefix('%'))
            .map(|k| k.trim_matches('"'));
        let bits = self.target.map_or(64, Target::bits);
        let dynamic = ix.and_then(|k| self.index_of(k)).or_else(|| {
            ix.filter(|_| self.is_slice(at.0))
                .map(|k| (Arg::Local(k.to_string()), bits))
        });
        let stride_ok = if self.wide_slices.contains(&at.0) {
            stride == Some(8) && self.allow_64
        } else {
            matches!(stride, Some(1 | 2 | 4))
        };
        if let (Some((x, w)), true, 3, Some(n)) = (dynamic, stride_ok, ps.len(), name) {
            let s = stride.expect("checked stride");
            self.at_index.insert(n.to_string(), (at.0, at.1, s, x, w));
            return Ok(true);
        }
        let k = ps
            .get(2)
            .and_then(|k| self.sized(k))
            .and_then(|k| k.trim().parse::<u32>().ok());
        match (ps.len(), stride, k, name) {
            (3, Some(s), Some(k), Some(n)) => {
                let off = s
                    .checked_mul(k)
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
}
