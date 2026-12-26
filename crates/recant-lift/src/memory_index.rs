//! The lifter's reading of `getelementptr` pointers, run-time indexes,
//! and their bounds (#361, #368, #511, #539, #545), called by
//! [`crate::memory`].
//!
//! A `getelementptr [inbounds] [nuw] T, ptr %q, iP %k` steps from a
//! constant-offset or run-time pointer `%q` by `T` (`i8` or `[S x i8]`):
//! a constant index shifts the byte offset; a run-time index records an
//! [`Indexed`] pointer when `T` is a 1-, 2-, or 4-byte step and `%k` is
//! a run-time index. On a 64-bit target `%k` must be `zext [nneg] iK %x
//! to i64` used only as a `getelementptr` index; on a 32-bit target it is
//! a `zext` to `i32` whose every use is an index (`crate::index_zext`),
//! else the `i32` word itself.
//!
//! The lifter bounds `%x` on its form alone: below `2^K`, at most `C`
//! when `%x` is `and %y, C`, at most `(2^K - 1) >> C` when `%x` is `lshr
//! %y, C`, or by `crate::index_phi` for a `phi`. Any `zext` or `sext` to
//! `i64` used any other way, and any `sext`, are refused by name.

use crate::error::Error;
use crate::llvm::Operand;
use crate::memory::Reading;
use crate::parse::{Reader, parts};

/// A pointer at a run-time index (#361, #368): `getelementptr` of stride
/// `stride` bytes from byte `off` of an array, at index `x`.
#[derive(Clone, Debug)]
pub(super) struct Indexed {
    /// The array.
    pub(super) array: usize,
    /// The byte offset of the pointer it steps from.
    pub(super) off: u32,
    /// The bytes of one step.
    pub(super) stride: u32,
    /// The index, before its `zext`.
    pub(super) x: Operand,
    /// The index's width.
    pub(super) from: u32,
    /// The lifter's bound of the index.
    pub(super) max: u32,
}

impl<'a> Reading<'a> {
    /// Does a `getelementptr` of the module take `%name` as its index (of
    /// the target's index type)? A `zext` to `i64` is read as an index only
    /// then; any other is left to the reader, which refuses its type.
    fn indexes_ptr(&self, name: &str, target: crate::target::Target) -> bool {
        let at = format!("{} %{name}", target.index());
        self.body
            .lines()
            .filter(|l| l.contains("getelementptr"))
            .any(|l| l.split(", ").any(|t| t.trim() == at))
    }

    /// The index `%ix` a `getelementptr` reads, before its `zext`, with its
    /// width and bound: a `zext` to `i64` read as one; on a 32-bit target
    /// a `zext` to `i32` read as one (`crate::index_zext`, #545), else
    /// (#511) the word itself, bounded by its form (`and`, `lshr`, a
    /// `zext` below `2^K`, or a `phi` by `crate::index_phi`, #539) or by
    /// nothing.
    fn index(
        &self,
        gep_name: &str,
        ix: &str,
        r: &Reader,
        past_entry: bool,
        is_table: bool,
    ) -> Option<(Operand, u32, u32)> {
        if r.counted {
            return Some((Operand::Local(ix.into()), 64, u32::MAX));
        }
        let max = || {
            let phi = || crate::index_phi::bound(self.body, ix);
            let guard = || {
                past_entry
                    .then(|| panic_guard_bound(self.body, ix, r.noreturn, r.target))
                    .flatten()
            };
            let base = self
                .maxes
                .get(ix)
                .copied()
                .or_else(phi)
                .or_else(guard)
                .unwrap_or(u32::MAX);
            let refined = (past_entry && is_table)
                .then(|| {
                    crate::table_bound::bound_at(self.body, gep_name, ix, r.noreturn, r.target)
                })
                .flatten();
            refined.map_or(base, |b| base.min(b))
        };
        match (self.indexes.get(ix), r.target.index_bits()) {
            (None, 32) => Some((Operand::Local(ix.into()), 32, max())),
            (at, _) => at.cloned(),
        }
    }

    /// A `getelementptr` line as a constant-offset or run-time pointer.
    pub(super) fn gep(
        &mut self,
        r: &Reader,
        line: usize,
        name: String,
        rest: &str,
        past_entry: bool,
    ) -> Result<bool, Error> {
        let rest = rest
            .trim_start_matches("inbounds ")
            .trim_start_matches("nuw ");
        let ps = parts(rest);
        let [ty, base, k] = ps.as_slice() else {
            return Ok(false);
        };
        let stride = match *ty {
            "i8" => Some(1),
            t => t
                .strip_prefix('[')
                .and_then(|t| t.strip_suffix(" x i8]"))
                .and_then(|n| n.trim().parse::<u32>().ok()),
        };
        if let Some(mut at) = base
            .strip_prefix("ptr %")
            .and_then(|q| self.dynamic.get(q.trim_matches('"')).cloned())
        {
            let c = r
                .target
                .after_index(k)
                .and_then(|k| k.trim().parse::<u32>().ok());
            at.off = stride
                .zip(c)
                .and_then(|(s, c)| s.checked_mul(c))
                .and_then(|d| at.off.checked_add(d))
                .ok_or_else(|| {
                    r.unsupported(
                        line,
                        format!(
                            "a pointer into `%{}` at two run-time indexes or past 2^32 bytes (`{}`)",
                            self.arrays[at.array].0, ps[2]
                        ),
                    )
                })?;
            self.dynamic.insert(name, at);
            return Ok(true);
        }
        let Some((a, off)) = self.ptr(r, line, base)? else {
            return Ok(false);
        };
        let stride_ok = if self.wide_slices.contains(&a) {
            stride == Some(8) && r.two64
        } else {
            matches!(stride, Some(1 | 2 | 4))
        };
        if let Some(ix) = r
            .target
            .after_index(k)
            .and_then(|k| k.strip_prefix('%'))
            .map(|k| k.trim_matches('"'))
            && stride_ok
        {
            let stride = stride.expect("checked stride");
            let is_table = self.arrays[a].3.is_some();
            if let Some((x, from, max)) = self.index(&name, ix, r, past_entry, is_table) {
                self.dynamic.insert(
                    name,
                    Indexed {
                        array: a,
                        off,
                        stride,
                        x,
                        from,
                        max,
                    },
                );
                return Ok(true);
            }
            if self.is_slice(a) {
                let x = Operand::Local(ix.to_string());
                self.dynamic.insert(
                    name,
                    Indexed {
                        array: a,
                        off,
                        stride,
                        x,
                        from: r.target.index_bits(),
                        max: 0,
                    },
                );
                return Ok(true);
            }
        }
        let k = r
            .target
            .after_index(k)
            .and_then(|k| k.trim().parse::<u32>().ok());
        let (Some(stride), Some(k)) = (stride, k) else {
            return Err(r.unsupported(
                line,
                format!(
                    "a pointer into `%{}` at a run-time index or of type `{ty}` (`{}`)",
                    self.arrays[a].0, ps[2]
                ),
            ));
        };
        let Some(at) = stride.checked_mul(k).and_then(|d| off.checked_add(d)) else {
            return Err(r.unsupported(
                line,
                format!(
                    "a pointer into `%{}` at an offset of 2^32 bytes or more",
                    self.arrays[a].0
                ),
            ));
        };
        self.ptrs.insert(name, (a, at));
        Ok(true)
    }

    /// A `zext`, `sext`, `and`, or `lshr` line as a run-time index or its
    /// form bound.
    pub(super) fn index_op(
        &mut self,
        r: &Reader,
        line: usize,
        name: String,
        op: &str,
        rest: &str,
    ) -> Result<bool, Error> {
        if r.counted && matches!(op, "zext" | "sext") {
            return Ok(false);
        }
        match op {
            // a word widened to an `i64` index, bounded on its form (the
            // module documentation); its uses must be run-time indexes. On a
            // 32-bit target the same when every use is one (#545,
            // `crate::index_zext`); else a word, bounded below `2^K`
            "zext"
                if rest
                    .trim_end()
                    .strip_suffix(r.target.index())
                    .is_some_and(|x| x.ends_with(" to "))
                    && (r.target.index_bits() == 32 || self.indexes_ptr(&name, r.target)) =>
            {
                let src = rest
                    .trim_start_matches("nneg ")
                    .trim_end()
                    .trim_end_matches(r.target.index())
                    .trim_end()
                    .trim_end_matches(" to");
                let (from, x) = r.typed(line, src)?;
                let max = match &x {
                    Operand::Local(v) => self.maxes.get(v).copied().unwrap_or(u32::MAX),
                    Operand::Const(c) => *c,
                    Operand::Undef => u32::MAX,
                }
                .min(crate::ops::mask(from));
                if r.target.index_bits() == 32
                    && !crate::index_zext::part_of_access(self.body, &name, r.target)
                {
                    self.maxes.insert(name, crate::ops::mask(from));
                    return Ok(false);
                }
                self.indexes.insert(name, (x, from, max));
                Ok(true)
            }
            "zext" | "sext" if !r.two64 && !self.arrays.is_empty() && rest.trim_end().ends_with(" to i64") => {
                Err(r.unsupported(
                    line,
                    format!(
                        "a run-time index into an array (`%{name}`, widened to `i64`): the lifter bounds a `zext` that a `getelementptr` reads only"
                    ),
                ))
            }
            "and" | "lshr" => {
                if let Some(m) = crate::table::const_mask_bound(r, line, op, rest) {
                    self.maxes.insert(name, m);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    /// The element `k` an access of width `w` at run-time pointer `at`
    /// steps from, and the array's words from there: the index must stay
    /// below their count, in steps of one word.
    pub(super) fn indexed(
        &mut self,
        r: &Reader,
        line: usize,
        at: &Indexed,
        w: u32,
    ) -> Result<(u32, u32), Error> {
        let k = self.element(r, line, (at.array, at.off), w)?;
        Ok((k, self.arrays[at.array].1 / (w / 8) - k))
    }

    /// The refusal of a run-time access of width `w` at `at` whose step is
    /// not its width or whose bound is not below the `left` words.
    pub(super) fn unbounded(
        &self,
        r: &Reader,
        line: usize,
        at: &Indexed,
        w: u32,
        left: u32,
    ) -> Error {
        let (array, bytes, ..) = &self.arrays[at.array];
        r.unsupported(
            line,
            format!(
                "a run-time index into an array (`%{array}`, {bytes} bytes, an `i{w}` access in steps of {} bytes from byte {}) that the lifter bounds at {}: only steps of the access's width, below the {left} words from there",
                at.stride, at.off, at.max
            ),
        )
    }
}

/// Upper bound on an `i32` index `ix` proven by an entry-block guarded panic:
/// the entry block defines `%c = icmp [samesign] <pred> i32 %ix, N` and ends in
/// `br i1 %c, label %t, label %f` where strictly one target is a panic block
/// (`[tail] call void @<noreturn>(...)` + `unreachable`). Because the entry
/// block has no predecessors in LLVM IR, every non-entry non-panic block is
/// strictly dominated by the non-panicking arm of that branch.
fn panic_guard_bound(
    body: &str,
    ix: &str,
    noreturn: &[String],
    target: crate::target::Target,
) -> Option<u32> {
    let mut blocks: Vec<(String, Vec<&str>)> = Vec::new();
    for raw in body.lines().skip(1) {
        let t = crate::line::text(raw).ok()?;
        if t == "}" {
            break;
        }
        if t.trim().is_empty() || t.trim_start().starts_with("#dbg_") {
            continue;
        }
        if !t.starts_with(' ') {
            let label = t.strip_suffix(':')?.trim_matches('"').to_string();
            blocks.push((label, Vec::new()));
        } else {
            if blocks.is_empty() {
                blocks.push((String::new(), Vec::new()));
            }
            blocks.last_mut()?.1.push(t.trim());
        }
    }
    let entry = blocks.first()?;
    let term = *entry.1.last()?;
    let rest = term.strip_prefix("br ")?;
    let [cond_part, t_part, f_part] = parts(rest)[..] else {
        return None;
    };
    let cond_name = cond_part.strip_prefix("i1 %")?.trim_matches('"');
    let t_lbl = t_part.strip_prefix("label %")?.trim_matches('"');
    let f_lbl = f_part.strip_prefix("label %")?.trim_matches('"');

    let is_panic_blk = |lbl: &str| -> bool {
        let Some((_, insts)) = blocks.iter().skip(1).find(|(l, _)| l == lbl) else {
            return false;
        };
        if insts.len() < 2 || insts[insts.len() - 1] != "unreachable" {
            return false;
        }
        let call = insts[insts.len() - 2]
            .strip_prefix("tail ")
            .unwrap_or(insts[insts.len() - 2]);
        let Some(after) = call.strip_prefix("call void @") else {
            return false;
        };
        let callee = after
            .split('(')
            .next()
            .unwrap_or_default()
            .trim_matches('"');
        noreturn.iter().any(|n| n == callee)
    };
    let panic_on = match (is_panic_blk(t_lbl), is_panic_blk(f_lbl)) {
        (true, false) => true,
        (false, true) => false,
        _ => return None,
    };

    let idx_ty = target.index();
    for &inst in &entry.1[..entry.1.len() - 1] {
        let Some((lhs, rhs)) = inst.split_once(" = ") else {
            continue;
        };
        if lhs.strip_prefix('%').map(|n| n.trim_matches('"')) != Some(cond_name) {
            continue;
        }
        let after = rhs.strip_prefix("icmp ")?;
        let after = after.strip_prefix("samesign ").unwrap_or(after);
        let (pred, ops) = after.split_once(' ')?;
        let [a, b] = parts(ops)[..] else {
            return None;
        };
        let (ty, lhs_op) = a.split_once(' ')?;
        if ty != idx_ty || lhs_op.strip_prefix('%').map(|n| n.trim_matches('"')) != Some(ix) {
            return None;
        }
        let n: u32 = b.trim().parse().ok()?;
        return match (pred, panic_on) {
            ("ult", false) | ("uge", true) => n.checked_sub(1),
            ("ule", false) | ("ugt", true) => Some(n),
            _ => None,
        };
    }
    None
}
