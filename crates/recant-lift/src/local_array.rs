//! Reversible lowering of typed and dynamically-indexed local `alloca` arrays
//! (#507, #462).
//!
//! Every run-time `getelementptr` into an array recognized by
//! [`crate::local_array_scan::scan`] is statically verified against
//! [`crate::local_bounds::IndexBounds`]. Verified dynamic loads and stores
//! lower to reversible `icmp eq` + `select` multiplexers over the reachable
//! elements, requiring every reachable element to be initialized on all paths.

use crate::local::{Fail, Pass};
use crate::local_array_scan::{ArraySpec, GepTy, const_gep_offset, gep_flags, parse_gep_ty};
use crate::local_region::Kind;

/// A verified dynamic pointer into a local array.
#[derive(Clone, Debug)]
pub(crate) struct DynPtr {
    pub(crate) local: usize,
    pub(crate) base_elem: u32,
    pub(crate) max_idx: u32,
    pub(crate) idx_ty: String,
    pub(crate) idx_val: String,
}

impl Pass {
    /// Look up a dynamic local-array pointer operand.
    pub(crate) fn arr_dyn_at(&self, t: &str) -> Option<DynPtr> {
        match crate::line::operand(t)? {
            ('%', q) => self.arr_dyn_ptrs.get(&q).cloned(),
            _ => None,
        }
    }

    fn arr_fresh(&self, l: usize, n: String) -> Result<String, Fail> {
        let plain = n
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
        match plain && !self.defined.contains(&n) {
            true => Ok(n),
            false => Err((Some(l), format!("a value `%{n}` it cannot name"))),
        }
    }

    /// Lower a `getelementptr` into an `ArraySpec` local array with static
    /// bounds verification.
    pub(crate) fn array_gep(&mut self, v: String, ps: &[&str]) -> Result<(), Fail> {
        let (l, off) = self.at(ps[1]).unwrap_or_default();
        let spec = self.arr_specs[&l];
        let total = self.locals[l].bytes;
        if let Some(e) = const_gep_offset(ps, self.target, off, total) {
            self.ptrs.insert(v, (l, e));
            return Ok(());
        }
        let (_, _, ty_str) = gep_flags(ps[0]);
        let Some(ty) = parse_gep_ty(ty_str) else {
            return Err((Some(l), format!("a pointer `%{v}` with type `{}`", ps[0])));
        };
        let (idx_tok, arr_cap) = match (ps.len(), ty) {
            (3, GepTy::Scalar(b)) if b == spec.elem_bytes => (ps[2], None),
            (3, GepTy::Array { count, elem_bytes })
                if count.saturating_mul(elem_bytes) == spec.elem_bytes =>
            {
                (ps[2], None)
            }
            (4, GepTy::Array { count, elem_bytes }) if elem_bytes == spec.elem_bytes => {
                let k0 = self
                    .target
                    .after_index(ps[2])
                    .and_then(|k| k.trim().parse::<i64>().ok());
                if k0 != Some(0) {
                    return Err((
                        Some(l),
                        format!("a pointer `%{v}` with non-zero outer array index"),
                    ));
                }
                (ps[3], Some(count))
            }
            _ => {
                return Err((
                    Some(l),
                    format!("a pointer `%{v}` whose stride mismatches element size"),
                ));
            }
        };
        if !off.is_multiple_of(spec.elem_bytes) {
            return Err((
                Some(l),
                format!("a dynamic pointer `%{v}` at misaligned byte {off}"),
            ));
        }
        let base_elem = off / spec.elem_bytes;
        let idx_ty = idx_tok
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        if idx_ty != self.target.index() {
            return Err((
                Some(l),
                format!("a dynamic pointer `%{v}` with index type `{idx_ty}`"),
            ));
        }
        let raw_idx = idx_tok.split_whitespace().last().unwrap_or_default();
        let idx_val = self.operand_of(idx_tok);
        let max_idx = self
            .idx_bounds
            .upper(&self.cur_block, raw_idx)
            .or_else(|| self.idx_bounds.upper(&self.cur_block, &idx_val))
            .ok_or_else(|| {
                (
                    Some(l),
                    format!("a dynamic index `{raw_idx}` with no static upper bound"),
                )
            })?;
        if let Some(cap) = arr_cap
            && max_idx >= cap
        {
            return Err((
                Some(l),
                format!("index upper bound {max_idx} out of bounds for {cap} elements"),
            ));
        }
        self.bind_index(
            v,
            DynPtr {
                local: l,
                base_elem,
                max_idx,
                idx_ty,
                idx_val,
            },
        )
    }

    /// A constant step from a bounded pointer keeps the same selector. Check
    /// the entire translated interval, including its last reachable element.
    pub(crate) fn array_step(&mut self, v: String, ps: &[&str]) -> Result<(), Fail> {
        let mut dp = self
            .arr_dyn_at(ps[1])
            .ok_or((None, "missing pointer".into()))?;
        let l = dp.local;
        let size = self.arr_specs[&l].elem_bytes;
        let off = const_gep_offset(ps, self.target, dp.base_elem * size, self.locals[l].bytes)
            .ok_or_else(|| {
                (
                    Some(l),
                    format!("pointer `%{v}` has an unproven offset from a dynamic index"),
                )
            })?;
        if !off.is_multiple_of(size) {
            return Err((
                Some(l),
                format!("pointer `%{v}` overlaps elements at byte {off}"),
            ));
        }
        dp.base_elem = off / size;
        self.bind_index(v, dp)
    }

    fn bind_index(&mut self, v: String, dp: DynPtr) -> Result<(), Fail> {
        let len = self.arr_specs[&dp.local].len;
        let hi = u64::from(dp.base_elem) + u64::from(dp.max_idx);
        if hi >= u64::from(len) {
            return Err((
                Some(dp.local),
                format!("index upper bound {hi} out of bounds for {len} elements"),
            ));
        }
        self.arr_dyn_ptrs.insert(v, dp);
        Ok(())
    }

    fn read_elem(
        &mut self,
        l: usize,
        off: u32,
        spec: ArraySpec,
        what: &str,
    ) -> Result<String, Fail> {
        let local = &self.locals[l];
        let found = match spec.kind {
            Kind::Cell => local.cells.get(&off).cloned(),
            Kind::Half => local.halves.get(&off).cloned(),
            Kind::Word => local.words.get(&off).cloned(),
            Kind::Wide => local.wide.get(&off).cloned(),
        };
        match found {
            Some(v) => Ok(v),
            None => {
                let why = format!("{what} of byte {off} before a store or a fill sets it");
                self.inherited(l, off, spec.kind, why)
            }
        }
    }

    pub(crate) fn write_elem(&mut self, l: usize, off: u32, spec: ArraySpec, v: String) {
        let local = &mut self.locals[l];
        local.touched.push((off, spec.elem_bytes));
        match spec.kind {
            Kind::Cell => {
                local.cells.insert(off, v);
            }
            Kind::Half => {
                local.halves.insert(off, v);
            }
            Kind::Word => {
                local.words.insert(off, v);
            }
            Kind::Wide => {
                local.wide.insert(off, v);
            }
        }
    }

    fn value_escapes_local(&self, val_part: &str) -> bool {
        crate::line::names(val_part)
            .unwrap_or_default()
            .iter()
            .any(|(s, n)| {
                *s == '%'
                    && (self.ptrs.contains_key(n)
                        || self.dyn_ptrs.contains_key(n)
                        || self.arr_dyn_ptrs.contains_key(n))
            })
    }

    /// Constant-offset store into an `ArraySpec` local array.
    pub(crate) fn array_store_const(
        &mut self,
        (l, off): (usize, u32),
        ps: &[&str],
    ) -> Result<bool, Fail> {
        let spec = self.arr_specs[&l];
        let prefix = format!("{} ", spec.ty());
        if off == 0
            && spec.elem_bytes < 4
            && self.locals[l].bytes == 4
            && crate::local_array_scan::zero_word(ps, &self.locals[l].name)
        {
            for j in 0..spec.len {
                self.write_elem(l, j * spec.elem_bytes, spec, "0".into());
            }
            self.touched_word = true;
            return Ok(true);
        }
        if self.value_escapes_local(ps[0]) || ps.len() != 3 || !ps[0].starts_with(&prefix) {
            return Ok(false);
        }
        let bytes = self.locals[l].bytes;
        if !off.is_multiple_of(spec.elem_bytes)
            || off.checked_add(spec.elem_bytes).is_none_or(|e| e > bytes)
        {
            return Err((Some(l), format!("a store at byte {off} of {bytes}")));
        }
        let v = self.operand_of(ps[0]);
        self.write_elem(l, off, spec, v);
        self.touched_word = true;
        Ok(true)
    }

    /// Constant-offset load from an `ArraySpec` local array.
    pub(crate) fn array_load_const(
        &mut self,
        v: &str,
        (l, off): (usize, u32),
        ps: &[&str],
    ) -> Result<bool, Fail> {
        let spec = self.arr_specs[&l];
        if ps.len() != 3 || ps[0] != spec.ty() {
            return Ok(false);
        }
        let bytes = self.locals[l].bytes;
        if !off.is_multiple_of(spec.elem_bytes)
            || off.checked_add(spec.elem_bytes).is_none_or(|e| e > bytes)
        {
            return Err((Some(l), format!("a load at byte {off} of {bytes}")));
        }
        let val = self.read_elem(l, off, spec, "a load")?;
        self.forward.insert(v.to_string(), val);
        self.touched_word = true;
        Ok(true)
    }

    /// Zero-fill (`llvm.memset`) of an `ArraySpec` local array.
    pub(crate) fn array_fill(&mut self, (l, off): (usize, u32), args: &[&str]) -> Result<(), Fail> {
        let spec = self.arr_specs[&l];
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
        if !off.is_multiple_of(spec.elem_bytes) || !len.is_multiple_of(spec.elem_bytes) {
            return Err((
                Some(l),
                format!("a fill of {len} bytes at byte {off}, not whole elements"),
            ));
        }
        if off.checked_add(len).is_none_or(|e| e > bytes) {
            return Err((
                Some(l),
                format!("a fill of {len} bytes at byte {off} past its {bytes} bytes"),
            ));
        }
        for k in 0..len / spec.elem_bytes {
            self.write_elem(l, off + k * spec.elem_bytes, spec, "0".into());
        }
        Ok(())
    }

    pub(crate) fn emit_idx(
        &mut self,
        n: usize,
        l: usize,
        id: usize,
        ty: String,
        value: String,
    ) -> Result<(String, String), Fail> {
        if let Some(unwrapped) = self.idx_bounds.unwrap_zext_index(&value) {
            return Ok(unwrapped);
        }
        if ty == "i64" {
            let narrowed = self.arr_fresh(l, format!("arr.{id}.idx"))?;
            self.out
                .push((n, format!("  %{narrowed} = trunc i64 {value} to i32")));
            Ok(("i32".into(), format!("%{narrowed}")))
        } else {
            Ok((ty, value))
        }
    }

    /// Statically-bounded dynamic load from an `ArraySpec` local array.
    pub(crate) fn array_load_dyn(&mut self, n: usize, v: &str, ps: &[&str]) -> Result<(), Fail> {
        let dp = self
            .arr_dyn_at(ps[1])
            .ok_or((None, "missing pointer".into()))?;
        let spec = self.arr_specs[&dp.local];
        if ps.len() != 3 || ps[0] != spec.ty() {
            return Err((
                Some(dp.local),
                format!("a dynamic load `{}` from `{}` array", ps[0], spec.ty()),
            ));
        }
        let mut vals = Vec::with_capacity((dp.max_idx + 1) as usize);
        for j in 0..=dp.max_idx {
            let off = (dp.base_elem + j) * spec.elem_bytes;
            vals.push(self.read_elem(dp.local, off, spec, "a dynamic load")?);
        }
        self.touched_word = true;
        if dp.max_idx == 0 {
            self.forward.insert(v.to_string(), vals[0].clone());
            return Ok(());
        }
        let id = self.region.stores;
        self.region.stores += 1;
        let (cmp_ty, cmp_val) = self.emit_idx(n, dp.local, id, dp.idx_ty, dp.idx_val)?;
        let ty = spec.ty();
        let mut acc = vals[0].clone();
        for (j, elem) in vals.iter().enumerate().skip(1) {
            let eq = self.arr_fresh(dp.local, format!("arr.{id}.{j}.eq"))?;
            self.out
                .push((n, format!("  %{eq} = icmp eq {cmp_ty} {cmp_val}, {j}")));
            let dst = if j == dp.max_idx as usize {
                v.to_string()
            } else {
                self.arr_fresh(dp.local, format!("arr.{id}.{j}"))?
            };
            self.out.push((
                n,
                format!("  %{dst} = select i1 %{eq}, {ty} {elem}, {ty} {acc}"),
            ));
            acc = format!("%{dst}");
        }
        Ok(())
    }

    /// Statically-bounded dynamic store into an `ArraySpec` local array.
    pub(crate) fn array_store_dyn(&mut self, n: usize, ps: &[&str]) -> Result<(), Fail> {
        let dp = self
            .arr_dyn_at(ps[1])
            .ok_or((None, "missing pointer".into()))?;
        let spec = self.arr_specs[&dp.local];
        let prefix = format!("{} ", spec.ty());
        if self.value_escapes_local(ps[0]) || ps.len() != 3 || !ps[0].starts_with(&prefix) {
            return Err((
                Some(dp.local),
                format!("a dynamic store `{}` into `{}` array", ps[0], spec.ty()),
            ));
        }
        let val = self.operand_of(ps[0]);
        let mut olds = Vec::with_capacity((dp.max_idx + 1) as usize);
        for j in 0..=dp.max_idx {
            let off = (dp.base_elem + j) * spec.elem_bytes;
            olds.push(self.read_elem(dp.local, off, spec, "a dynamic store")?);
        }
        self.touched_word = true;
        if dp.max_idx == 0 {
            self.write_elem(dp.local, dp.base_elem * spec.elem_bytes, spec, val);
            return Ok(());
        }
        let id = self.region.stores;
        self.region.stores += 1;
        let (cmp_ty, cmp_val) = self.emit_idx(n, dp.local, id, dp.idx_ty, dp.idx_val)?;
        let ty = spec.ty();
        for (j, old) in olds.into_iter().enumerate() {
            let eq = self.arr_fresh(dp.local, format!("arr.{id}.{j}.eq"))?;
            let dst = self.arr_fresh(dp.local, format!("arr.{id}.{j}"))?;
            self.out
                .push((n, format!("  %{eq} = icmp eq {cmp_ty} {cmp_val}, {j}")));
            self.out.push((
                n,
                format!("  %{dst} = select i1 %{eq}, {ty} {val}, {ty} {old}"),
            ));
            let off = (dp.base_elem + j as u32) * spec.elem_bytes;
            self.write_elem(dp.local, off, spec, format!("%{dst}"));
        }
        Ok(())
    }
}
