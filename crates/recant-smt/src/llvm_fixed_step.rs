//! The lines of [`crate::llvm_fixed`]'s walk (#1031): each instruction
//! run on the walk's state, a constant one evaluated (LLVM's integer
//! instructions, each flag the constants violate refused), any other
//! written; stores and intrinsics on the bytes. Trusted code, written
//! apart from the lifter's (`recant_lift::fixed_ins`).

use crate::llvm_fixed_ins::{Ins, Op, Opnd};
use crate::llvm_fixed_mem::{Arr, B, V, spelled, sx, within};
use crate::llvm_fixed_walk::{At, Walker};
use crate::llvm_trip_fold::copy_name;
use std::collections::btree_map::Entry;

pub(crate) fn mask(w: u32) -> u64 {
    if w >= 64 { u64::MAX } else { (1 << w) - 1 }
}

fn poison(f: &str) -> String {
    format!("`{f}` that the constants violate (a poison value)")
}

/// A constant integer instruction's value (the lifter's `fixed_val`).
fn constant(op: &Op, xs: &[u64]) -> Result<u64, String> {
    let w = op.width.unwrap_or(0);
    let has = |f: &str| op.flags.iter().any(|x| x == f);
    let c = op.code.as_str();
    if ["zext", "sext", "trunc"].contains(&c) {
        let (a, k) = (xs[0], op.result);
        return match c {
            "zext" if has("nneg") && a >> (w - 1) == 1 => Err(poison("nneg")),
            "zext" => Ok(a),
            "sext" => Ok(sx(a, w) as u64 & mask(k)),
            _ if has("nuw") && a > mask(k) => Err(poison("nuw")),
            _ if has("nsw") && sx(a, w) != sx(a & mask(k), k) => Err(poison("nsw")),
            _ => Ok(a & mask(k)),
        };
    }
    let (a, b) = (xs[0], xs[1]);
    if c == "icmp" {
        if has("samesign") && a >> (w - 1) != b >> (w - 1) {
            return Err(poison("samesign"));
        }
        let (p, q) = (sx(a, w), sx(b, w));
        let r = match op.pred.as_str() {
            "eq" => a == b,
            "ne" => a != b,
            "ult" => a < b,
            "ule" => a <= b,
            "ugt" => a > b,
            "uge" => a >= b,
            "slt" => p < q,
            "sle" => p <= q,
            "sgt" => p > q,
            "sge" => p >= q,
            x => return Err(format!("`icmp {x}`")),
        };
        return Ok(u64::from(r));
    }
    if (c == "shl" || c == "lshr" || c == "ashr") && b >= u64::from(w) {
        return Err(poison(&format!("{c} by {b}")));
    }
    let (p, q) = (sx(a, w), sx(b, w));
    if c == "sdiv" {
        if q == 0 {
            return Err(poison("sdiv by 0"));
        }
        let min = -(1i128 << (w - 1));
        if p == min && q == -1 {
            return Err(poison("sdiv overflow"));
        }
        if has("exact") && p % q != 0 {
            return Err(poison("exact"));
        }
        return Ok((p / q) as u64 & mask(w));
    }
    let (full, exact): (u128, i128) = match c {
        "add" => (u128::from(a) + u128::from(b), p + q),
        "sub" => (u128::from(a).wrapping_sub(u128::from(b)), p - q),
        "mul" => (u128::from(a) * u128::from(b), p * q),
        "shl" => (u128::from(a) << b, p << b),
        "lshr" => (u128::from(a >> b), 0),
        "ashr" => ((p >> b) as u128, 0),
        "and" => (u128::from(a & b), 0),
        "or" => (u128::from(a | b), 0),
        "xor" => (u128::from(a ^ b), 0),
        _ => return Err(format!("a constant `{c}` the walk does not evaluate")),
    };
    let r = full as u64 & mask(w);
    let fits = if c == "sub" {
        a >= b
    } else {
        full <= u128::from(mask(w))
    };
    if has("nuw") && !fits {
        return Err(poison("nuw"));
    }
    if has("nsw") && sx(r, w) != exact {
        return Err(poison("nsw"));
    }
    if has("exact") && a & mask(b as u32) != 0 {
        return Err(poison("exact"));
    }
    if has("disjoint") && a & b != 0 {
        return Err(poison("disjoint"));
    }
    Ok(r)
}

/// The pointer operand `o` as (array, offset).
fn ptr(w: &mut Walker, o: &Opnd, at: &At) -> Result<(usize, i64), String> {
    match w.resolve(o, None, at)? {
        V::P(k, off) => Ok((k, off)),
        _ => Err(format!("`{o:?}`, no pointer into an array")),
    }
}

impl Walker<'_> {
    /// Run one line that is no phi and no terminator.
    pub(crate) fn step(&mut self, at: &mut At, ins: &Ins) -> Result<(), String> {
        let (d, v) = match ins {
            Ins::Alloca(d, size) => {
                if self.arrs.iter().any(|a| a.name == *d) {
                    return Err(format!("`%{d}` allocated twice"));
                }
                if self.depth != 0 {
                    return Err(format!("`%{d}` allocated on an arm of a branch"));
                }
                self.arrs.push(Arr {
                    name: d.clone(),
                    size: *size,
                    local: true,
                    ro: false,
                    wo: false,
                    tagged: false,
                    init: None,
                });
                let k = self.arrs.len() - 1;
                for o in 0..*size {
                    at.mem.insert((k, o), B::Unset);
                }
                (d, V::P(k, 0))
            }
            Ins::Gep(d, stride, (inb, nuw), p, ix, i) => {
                if ix != self.text.ix {
                    return Err(format!("an index of type `{ix}`"));
                }
                let V::P(k, off) = self.resolve(p, None, at)? else {
                    return Err("a getelementptr of a pointer into no array".into());
                };
                let iw = crate::llvm_fixed_ins::int_type(ix);
                let V::K(x, w) = self.val(i, iw, at)? else {
                    let shown = match i {
                        Opnd::Local(n) => format!("%{n}"),
                        o => format!("{o:?}"),
                    };
                    return Err(format!(
                        "a run-time index `{shown}` into `{}`",
                        self.arrs[k].shown()
                    ));
                };
                let x = sx(x, w) as i64;
                let to = x
                    .checked_mul(*stride)
                    .and_then(|delta| off.checked_add(delta))
                    .ok_or_else(|| "a pointer offset overflow".to_string())?;
                if *nuw && x < 0 {
                    return Err("`nuw` that the constants violate (a poison value)".into());
                }
                if *inb && !(0..=i64::from(self.arrs[k].size)).contains(&to) {
                    return Err(format!(
                        "`inbounds` offset {to} past `{}`",
                        self.arrs[k].shown()
                    ));
                }
                (d, V::P(k, to))
            }
            Ins::Load(d, w, p) => {
                let V::P(k, off) = self.resolve(p, None, at)? else {
                    return Err("a load through a pointer into no array".into());
                };
                let next = copy_name(d, self.names.get(d).copied().unwrap_or(0));
                let got = self
                    .text
                    .load(&mut at.mem, &self.arrs, (k, off, *w), &next)?;
                if got == V::T(format!("%{next}"), *w) {
                    self.name(d);
                }
                (d, got)
            }
            Ins::Store(w, v, p) => return self.store(at, *w, v, p),
            Ins::Void(c, args) => return self.call(at, c, args),
            Ins::Int(d, op, rhs) => (d, self.int(at, d, op, rhs)?),
            _ => return Err("an instruction the walk does not take".into()),
        };
        at.vals.insert(d.clone(), v);
        Ok(())
    }

    fn store(&mut self, at: &mut At, w: u32, v: &Opnd, p: &Opnd) -> Result<(), String> {
        let x = self.val(v, Some(w), at)?;
        let (k, off) = ptr(self, p, at)?;
        let span = within(&self.arrs[k], off, w / 8)?;
        if self.arrs[k].ro {
            return Err(format!(
                "a store into `{}`, which is `readonly`",
                self.arrs[k].shown()
            ));
        }
        if w == 128 {
            if !self.arrs[k].local {
                return Err(format!(
                    "a store of `i128` into `{}`, no local array",
                    self.arrs[k].shown()
                ));
            }
            if off % 8 != 0 {
                return Err(format!(
                    "a misaligned `i128` access at offset {off} of `%{}`",
                    self.arrs[k].name
                ));
            }
        }
        self.text.widths.entry(k).or_default().insert(w);
        if self.arrs[k].wo {
            for o in span.clone() {
                self.text.store_widths.remove(&(k, o));
            }
            self.text.store_widths.insert((k, span.start), w);
        }
        for (i, o) in span.enumerate() {
            let b = match &x {
                V::K(c, _) if w <= 64 => B::K((c >> (8 * i)) as u8),
                V::K128(c) if w == 128 => B::K((c >> (8 * i)) as u8),
                V::T(t, _) => B::Put(t.clone(), w, i as u32),
                V::U => return Err(crate::llvm_fixed_mem::UNDEF.into()),
                V::P(..) | V::Nul => return Err("a store of a pointer".into()),
                _ => return Err(format!("a store of width `i{w}` with mismatched value")),
            };
            at.mem.insert((k, o), b);
        }
        Ok(())
    }

    fn call(&mut self, at: &mut At, c: &str, args: &[String]) -> Result<(), String> {
        let last = |i: usize| {
            args.get(i)
                .and_then(|a| a.split_whitespace().last())
                .and_then(|t| crate::llvm_fixed_ins::opnd(t).ok())
        };
        let pointer = |w: &mut Walker, i: usize, at: &At| match last(i) {
            Some(o) => ptr(w, &o, at),
            None => Err("an argument".to_string()),
        };
        let number = |w: &Walker, i: usize, at: &At| -> Result<u64, String> {
            let t: Vec<&str> = args
                .get(i)
                .map(|a| a.split_whitespace().collect())
                .unwrap_or_default();
            let [ty, x] = t.as_slice() else {
                return Err("an argument".into());
            };
            let width = crate::llvm_fixed_ins::int_type(ty);
            match crate::llvm_fixed_ins::opnd(x).and_then(|o| w.val(&o, width, at)) {
                Ok(V::K(k, _)) => Ok(k),
                _ => Err(format!("a length or byte `{x}` not constant")),
            }
        };
        match c {
            "llvm.experimental.noalias.scope.decl" => Ok(()),
            "llvm.lifetime.start.p0" | "llvm.lifetime.end.p0" => {
                let (k, _) = pointer(self, 0, at)?;
                if !self.arrs[k].local {
                    return Err(format!(
                        "a lifetime of `{}`, no local array",
                        self.arrs[k].shown()
                    ));
                }
                for o in 0..self.arrs[k].size {
                    at.mem.insert((k, o), B::Unset);
                }
                Ok(())
            }
            _ if c.starts_with("llvm.memset.p0.") => {
                let (k, off) = pointer(self, 0, at)?;
                let (byte, n) = (number(self, 1, at)?, number(self, 2, at)?);
                let n = u32::try_from(n).map_err(|_| "a fill's length".to_string())?;
                if self.arrs[k].ro {
                    return Err(format!(
                        "a fill of `{}`, which is `readonly`",
                        self.arrs[k].shown()
                    ));
                }
                for o in within(&self.arrs[k], off, n)? {
                    at.mem.insert((k, o), B::K(byte as u8));
                }
                Ok(())
            }
            _ if c.starts_with("llvm.memcpy.p0.p0.") => {
                let ((d, doff), (s, soff)) = (pointer(self, 0, at)?, pointer(self, 1, at)?);
                let n = u32::try_from(number(self, 2, at)?)
                    .map_err(|_| "a copy's length".to_string())?;
                let (da, sa) = (&self.arrs[d], &self.arrs[s]);
                if d == s {
                    return Err(format!("a copy within `{}`", da.shown()));
                }
                if da.ro {
                    return Err(format!("a copy into `{}`, which is `readonly`", da.shown()));
                }
                if sa.wo {
                    return Err(format!("a load of `%{}`, which is `writeonly`", sa.name));
                }
                let (from, to) = (within(sa, soff, n)?, within(da, doff, n)?);
                if let Some(init) = sa.init.clone() {
                    for (o, src_o) in to.zip(from) {
                        at.mem.insert((d, o), B::K(init[src_o as usize]));
                    }
                    return Ok(());
                }
                let (mut bytes, mut read) = (Vec::new(), false);
                for o in from {
                    // a caller's byte not read yet: read here (#1025)
                    if let Entry::Vacant(cell) = at.mem.entry((s, o)) {
                        let sa = &self.arrs[s];
                        if sa.wo {
                            return Err(format!("a load of `%{}`, which is `writeonly`", sa.name));
                        }
                        let p = self.text.addr(sa, o)?;
                        let v = self.text.fresh();
                        self.text.put(format!("%{v} = load i8, ptr {p}, align 1"))?;
                        cell.insert(B::Read(format!("%{v}"), 8, 0));
                        read = true;
                    }
                    let sa = &self.arrs[s];
                    bytes.push(match at.mem.get(&(s, o)) {
                        None | Some(B::Unset) => {
                            return Err(format!(
                                "a copy of a byte of `%{}` the walk does not know",
                                sa.name
                            ));
                        }
                        Some(B::Read(v, w, k)) => B::Put(v.clone(), *w, *k),
                        Some(b) => b.clone(),
                    });
                }
                for (o, b) in to.zip(bytes) {
                    at.mem.insert((d, o), b);
                }
                if read {
                    self.text.widths.entry(s).or_default().insert(8);
                }
                Ok(())
            }
            _ => Err(format!("a call of `@{c}` that the walk reaches")),
        }
    }

    /// An integer instruction: evaluated on constants, else written.
    fn int(&mut self, at: &At, d: &str, op: &Op, rhs: &str) -> Result<V, String> {
        if op.code == "icmp" && op.width.is_none() {
            return self.pointers(at, op);
        }
        if op.code == "select" {
            let undef = |k: usize| self.val(&op.args[k], op.width, at) == Ok(V::U);
            return match self.val(&op.args[0], Some(1), at)? {
                V::K(c, _) => self.resolve(&op.args[if c == 1 { 1 } else { 2 }], op.width, at),
                _ if op.width.is_none() => {
                    Err("a `select` of pointers on a value of the text".into())
                }
                _ if undef(1) || undef(2) => {
                    Err("a `select` of `undef` on a value of the text".into())
                }
                _ => self.write(at, d, op.result, rhs, true),
            };
        }
        if op.code == "freeze" {
            return match self.val(&op.args[0], op.width, at)? {
                V::K(k, _) => Ok(V::K(k, op.result)),
                V::U => Err(crate::llvm_fixed_mem::UNDEF.into()),
                V::T(..) => self.write(at, d, op.result, rhs, true),
                _ => Err("a pointer as an operand of an integer instruction".into()),
            };
        }
        if op.code == "add" && op.width == Some(128) {
            let a = self.val(&op.args[0], Some(128), at)?;
            let b = self.val(&op.args[1], Some(128), at)?;
            match (a, b) {
                (V::K128(0), v @ V::T(_, 128)) | (v @ V::T(_, 128), V::K128(0)) => return Ok(v),
                (V::K128(x), V::K128(y)) => {
                    if op.flags.iter().any(|f| f == "nuw") && x.checked_add(y).is_none() {
                        return Err(poison("nuw"));
                    }
                    if op.flags.iter().any(|f| f == "nsw")
                        && (x as i128).checked_add(y as i128).is_none()
                    {
                        return Err(poison("nsw"));
                    }
                    return Ok(V::K128(x.wrapping_add(y)));
                }
                _ => {}
            }
        }
        if op.width == Some(128) || op.result == 128 || op.code == "extractvalue" {
            return self.write(at, d, op.result, rhs, true);
        }
        if op.code != "call" {
            let mut ks = Vec::new();
            for a in &op.args {
                match self.val(a, op.width, at)? {
                    V::K(k, _) => ks.push(k),
                    _ => return self.write(at, d, op.result, rhs, true),
                }
            }
            return Ok(V::K(constant(op, &ks)?, op.result));
        }
        self.write(at, d, op.result, rhs, false)
    }

    /// `icmp eq|ne ptr a, b`: each `null` or inside its array; two
    /// arrays refused (#1025).
    fn pointers(&mut self, at: &At, op: &Op) -> Result<V, String> {
        let shown = |o: &Opnd| match o {
            Opnd::Local(n) => format!("%{n}"),
            Opnd::Global(g) => format!("@{g}"),
            Opnd::Null => "null".into(),
            Opnd::Undef => "undef".into(),
            Opnd::Lit(k) => k.to_string(),
        };
        if !["eq", "ne"].contains(&op.pred.as_str()) {
            let (a, b) = (shown(&op.args[0]), shown(&op.args[1]));
            return Err(format!(
                "a pointer compare `icmp {} ptr {a}, {b}`, not `eq`/`ne`",
                op.pred
            ));
        }
        let va = self.resolve(&op.args[0], None, at)?;
        let vb = self.resolve(&op.args[1], None, at)?;
        let place = |v: V| -> Result<Option<(usize, i64)>, String> {
            match v {
                V::Nul => Ok(None),
                V::P(k, off) if (0..=i64::from(self.arrs[k].size)).contains(&off) => {
                    Ok(Some((k, off)))
                }
                V::P(k, off) => Err(format!(
                    "a pointer at offset {off} of `{}` in a compare",
                    self.arrs[k].shown()
                )),
                _ => Err("a pointer compare of no pointer".into()),
            }
        };
        let (p, q) = (place(va)?, place(vb)?);
        if let (Some((j, _)), Some((k, _))) = (p, q)
            && j != k
        {
            return Err(format!(
                "a compare of pointers into two arrays `{}` and `{}`",
                self.arrs[j].shown(),
                self.arrs[k].shown()
            ));
        }
        Ok(V::K(u64::from((p == q) == (op.pred == "eq")), 1))
    }

    fn write(&mut self, at: &At, d: &str, w: u32, rhs: &str, pure: bool) -> Result<V, String> {
        let mut out = String::new();
        let mut from = 0;
        for (s, e, n) in crate::llvm_trip_fold::names(rhs) {
            out.push_str(&rhs[from..s]);
            out.push_str(&spelled(&self.val(
                &Opnd::Local(n.to_string()),
                Some(w),
                at,
            )?)?);
            from = e;
        }
        out.push_str(&rhs[from..]);
        let stem = pure && self.depth == 0;
        if stem {
            if self.seen_block != self.text.blocks.len() {
                self.seen.clear();
                self.seen_block = self.text.blocks.len();
            }
            if let Some((val, prev)) = self.seen.get(&out)
                && *prev < self.runs
            {
                return Ok(val.clone());
            }
        }
        let name = self.name(d);
        self.text.put(format!("%{name} = {out}"))?;
        let val = V::T(format!("%{name}"), w);
        if stem {
            self.seen.entry(out).or_insert((val.clone(), self.runs));
        }
        Ok(val)
    }
}
