//! The values and bytes of [`crate::llvm_fixed`]'s walk (#1031), and the
//! text it writes: trusted code, written apart from the lifter's
//! (`recant_lift::fixed_val`, `fixed_mem`). The rules are the lifter's
//! module documentation (`recant_lift::fixed`); the two texts are equal
//! byte for byte (the parity test).

use std::collections::{BTreeMap, BTreeSet};

/// A value: a constant (value, width), a value of the text (operand,
/// width), a pointer (array, byte offset), `null`, or `undef` (a picked
/// `select` arm, #1025: every use refused).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum V {
    K(u64, u32),
    K128(u128),
    T(String, u32),
    P(usize, i64),
    Nul,
    U,
}

/// Why a use of `undef` is refused (the lifter's words).
pub(crate) const UNDEF: &str = "a use of `undef` (a `select` arm the walk picked)";

/// A byte: unset, a constant, or byte `k` of a value of width `w` loaded
/// from the caller (`Read`) or stored (`Put`). A byte with no entry is
/// the caller's, not read yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum B {
    Unset,
    K(u8),
    Read(String, u32, u32),
    Put(String, u32, u32),
}

/// The bytes the walk knows, by (array, offset).
pub(crate) type Mem = BTreeMap<(usize, u32), B>;

/// An array: name, bytes, local, `readonly`, `writeonly`, optional
/// constant-global initializer bytes.
#[derive(Clone, Debug)]
pub(crate) struct Arr {
    pub(crate) name: String,
    pub(crate) size: u32,
    pub(crate) local: bool,
    pub(crate) ro: bool,
    pub(crate) wo: bool,
    pub(crate) tagged: bool,
    pub(crate) init: Option<Vec<u8>>,
}

impl Arr {
    /// Display name with sigil (`@name` for constant globals, `%name` otherwise).
    pub(crate) fn shown(&self) -> String {
        if self.init.is_some() {
            format!("@{}", self.name)
        } else {
            format!("%{}", self.name)
        }
    }
}

/// `x` (width `w`) as a signed number.
pub(crate) fn sx(x: u64, w: u32) -> i128 {
    if w < 64 && x >> (w - 1) & 1 == 1 {
        i128::from(x) - (1i128 << w)
    } else if w == 64 {
        i128::from(x as i64)
    } else {
        i128::from(x)
    }
}

/// Constant `x` of width `w` as LLVM writes it.
pub(crate) fn lit(x: u64, w: u32) -> String {
    if w == 1 {
        return if x & 1 == 1 { "true" } else { "false" }.to_string();
    }
    sx(x, w).to_string()
}

/// The text a value is written as.
pub(crate) fn spelled(v: &V) -> Result<String, String> {
    match v {
        V::K(x, w) => Ok(lit(*x, *w)),
        V::K128(x) => Ok((*x as i128).to_string()),
        V::T(t, _) => Ok(t.clone()),
        V::U => Err(UNDEF.into()),
        _ => Err("a pointer as an operand of an integer instruction".into()),
    }
}

/// The text written so far.
pub(crate) struct Text {
    pub(crate) blocks: Vec<(String, Vec<String>)>,
    made: usize,
    written: usize,
    pub(crate) ix: &'static str,
    /// The widths each array's loads and stores used.
    pub(crate) widths: BTreeMap<usize, BTreeSet<u32>>,
    /// Recorded store widths by `(array, offset)` for mixed-width `writeonly` slots.
    pub(crate) store_widths: BTreeMap<(usize, u32), u32>,
    pub(crate) tag_phis: BTreeMap<String, (String, String)>,
    pub(crate) tagged_joins: BTreeMap<usize, (String, String)>,
}

impl Text {
    pub(crate) fn new(ix: &'static str) -> Text {
        Text {
            blocks: Vec::new(),
            made: 0,
            written: 0,
            ix,
            widths: BTreeMap::new(),
            store_widths: BTreeMap::new(),
            tag_phis: BTreeMap::new(),
            tagged_joins: BTreeMap::new(),
        }
    }

    pub(crate) fn fresh(&mut self) -> String {
        let n = format!("fx.{}", self.made);
        self.made += 1;
        n
    }

    pub(crate) fn put(&mut self, line: String) -> Result<(), String> {
        self.written += 1;
        if self.written > 16_384 {
            return Err("more than 16384 lines written".into());
        }
        match self.blocks.last_mut() {
            Some((_, ls)) => {
                ls.push(format!("  {line}"));
                Ok(())
            }
            None => Err("a line before any block".into()),
        }
    }

    pub(crate) fn here(&self) -> String {
        self.blocks
            .last()
            .map(|(l, _)| l.clone())
            .unwrap_or_default()
    }

    pub(crate) fn addr(&mut self, a: &Arr, off: u32) -> Result<String, String> {
        if off == 0 {
            return Ok(format!("%{}", a.name));
        }
        let p = self.fresh();
        self.put(format!(
            "%{p} = getelementptr inbounds nuw i8, ptr %{}, {} {off}",
            a.name, self.ix
        ))?;
        Ok(format!("%{p}"))
    }

    /// A byte as an `i8` operand.
    fn eight(&mut self, b: &B) -> Result<String, String> {
        match b {
            B::K(c) => Ok(lit(u64::from(*c), 8)),
            B::Read(v, 8, _) | B::Put(v, 8, _) => Ok(v.clone()),
            B::Read(v, 128, _) | B::Put(v, 128, _) => {
                let _ = v;
                Err("a byte of an `i128` value".into())
            }
            B::Read(v, w, k) | B::Put(v, w, k) => {
                let from = if *k == 0 {
                    v.clone()
                } else {
                    let s = self.fresh();
                    self.put(format!("%{s} = lshr i{w} {v}, {}", 8 * k))?;
                    format!("%{s}")
                };
                let t = self.fresh();
                self.put(format!("%{t} = trunc i{w} {from} to i8"))?;
                Ok(format!("%{t}"))
            }
            B::Unset => Err("a byte no store set".into()),
        }
    }

    /// The word of width `w` that bytes `bs` (in order) make.
    pub(crate) fn word(&mut self, bs: &[B], w: u32) -> Result<V, String> {
        let mut konst = 0u128;
        let mut data = Vec::new();
        for (i, b) in bs.iter().enumerate() {
            match b {
                B::K(c) => konst |= u128::from(*c) << (8 * i),
                _ => data.push(i),
            }
        }
        if data.is_empty() {
            return Ok(if w == 128 {
                V::K128(konst)
            } else {
                V::K(konst as u64, w)
            });
        }
        let one = match &bs[0] {
            B::Read(v, x, 0) | B::Put(v, x, 0) if *x == w => Some(v.clone()),
            _ => None,
        };
        if let Some(v) = one {
            let same = |(i, b): (usize, &B)| matches!(b, B::Read(u, x, k) | B::Put(u, x, k) if *u == v && *x == w && *k as usize == i);
            if bs.iter().enumerate().all(same) {
                return Ok(V::T(v, w));
            }
        }
        if w == 128 {
            return Err("a partial `i128` load".into());
        }
        if w == 8 {
            return Ok(V::T(self.eight(&bs[0])?, 8));
        }
        let mut acc: Option<String> = None;
        for i in data {
            let b = self.eight(&bs[i])?;
            let z = self.fresh();
            self.put(format!("%{z} = zext i8 {b} to i{w}"))?;
            let mut piece = format!("%{z}");
            if i != 0 {
                let s = self.fresh();
                self.put(format!("%{s} = shl i{w} {piece}, {}", 8 * i))?;
                piece = format!("%{s}");
            }
            acc = Some(match acc {
                Some(a) => {
                    let o = self.fresh();
                    self.put(format!("%{o} = or i{w} {a}, {piece}"))?;
                    format!("%{o}")
                }
                None => piece,
            });
        }
        let mut acc = acc.unwrap_or_default();
        if konst != 0 {
            let o = self.fresh();
            self.put(format!("%{o} = or i{w} {acc}, {}", lit(konst as u64, w)))?;
            acc = format!("%{o}");
        }
        Ok(V::T(acc, w))
    }

    /// Load `w` bits at `off` of array `k` (named `def` when written).
    pub(crate) fn load(
        &mut self,
        m: &mut Mem,
        arrs: &[Arr],
        (k, off, w): (usize, i64, u32),
        def: &str,
    ) -> Result<V, String> {
        let span = within(&arrs[k], off, w / 8)?;
        if let Some(init) = &arrs[k].init {
            if w == 128 {
                return Err(format!(
                    "a load of `i128` from `{}`, no local array",
                    arrs[k].shown()
                ));
            }
            let mut val = 0u64;
            for (i, o) in span.enumerate() {
                val |= u64::from(init[o as usize]) << (8 * i);
            }
            return Ok(V::K(val, w));
        }
        if arrs[k].wo {
            return Err(format!(
                "a load of `%{}`, which is `writeonly`",
                arrs[k].name
            ));
        }
        if w == 128 {
            if !arrs[k].local {
                return Err(format!(
                    "a load of `i128` from `%{}`, no local array",
                    arrs[k].name
                ));
            }
            if off % 8 != 0 {
                return Err(format!(
                    "a misaligned `i128` access at offset {off} of `%{}`",
                    arrs[k].name
                ));
            }
        }
        self.widths.entry(k).or_default().insert(w);
        let got: Vec<Option<&B>> = span.clone().map(|o| m.get(&(k, o))).collect();
        if got.iter().all(Option::is_none) {
            let p = self.addr(&arrs[k], span.start)?;
            self.put(format!("%{def} = load i{w}, ptr {p}, align 1"))?;
            for (i, o) in span.enumerate() {
                m.insert((k, o), B::Read(format!("%{def}"), w, i as u32));
            }
            return Ok(V::T(format!("%{def}"), w));
        }
        if got.iter().any(Option::is_none) {
            return Err(format!("a load of `%{}` partly read before", arrs[k].name));
        }
        let bs: Vec<B> = got.into_iter().flatten().cloned().collect();
        if bs.contains(&B::Unset) {
            return Err(format!(
                "a load of a byte of `%{}` no store set",
                arrs[k].name
            ));
        }
        self.word(&bs, w)
    }
}

/// The offsets of `n` bytes at `off` of `a`, or the refusal.
pub(crate) fn within(a: &Arr, off: i64, n: u32) -> Result<std::ops::Range<u32>, String> {
    let end = off
        .checked_add(i64::from(n))
        .ok_or_else(|| "a pointer offset overflow".to_string())?;
    if off < 0 || end > i64::from(a.size) {
        return Err(format!(
            "an access of {n} bytes at offset {off} of `{}`, past its {} bytes",
            a.shown(),
            a.size
        ));
    }
    Ok(off as u32..end as u32)
}

/// The final stores (the lifter's `fixed_mem::finals`).
pub(crate) fn finals(t: &mut Text, m: &Mem, arrs: &[Arr]) -> Result<(), String> {
    let put = |b: Option<&B>| matches!(b, Some(B::Unset | B::K(_) | B::Put(..)));
    for (k, a) in arrs.iter().enumerate() {
        if a.local || a.init.is_some() || !(0..a.size).any(|o| put(m.get(&(k, o)))) {
            continue;
        }
        if let Some((la, lb)) = t.tagged_joins.get(&k) {
            let valid_tag = matches!(
                m.get(&(k, 0)),
                Some(B::Put(tag_var, 8, 0))
                    if t.tag_phis.get(tag_var) == Some(&(la.clone(), lb.clone()))
            );
            if !valid_tag {
                return Err(format!(
                    "tagged return slot `%{}` lacks a distinct branch tag",
                    a.name
                ));
            }
        }
        let used: Vec<u32> = t
            .widths
            .get(&k)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let w = match used.len() {
            1 => used[0],
            0 if whole32(m, k, a.size) => 32,
            0 => 8,
            _ if a.wo => {
                let mut at = 0u32;
                while at < a.size {
                    if (at..a.size).all(|o| !put(m.get(&(k, o)))) {
                        break;
                    }
                    if a.tagged && t.tagged_joins.contains_key(&k) && !put(m.get(&(k, at))) {
                        let next_at = (at + 1..a.size)
                            .find(|&o| put(m.get(&(k, o))))
                            .unwrap_or(a.size);
                        let valid_pad = t.store_widths.get(&(k, next_at)).is_some_and(|&sw| {
                            let sn = sw / 8;
                            at > 1 && sn > 1 && at.next_multiple_of(sn) == next_at
                        });
                        if valid_pad {
                            at = next_at;
                            continue;
                        }
                        return Err(format!("a word of `%{}` partly stored", a.name));
                    }
                    let Some(&sw) = t.store_widths.get(&(k, at)) else {
                        return Err(format!("a word of `%{}` partly stored", a.name));
                    };
                    let sn = sw / 8;
                    if sn == 0 || !at.is_multiple_of(sn) || at + sn > a.size {
                        return Err(format!("a word of `%{}` partly stored", a.name));
                    }
                    let cells: Vec<Option<&B>> = (at..at + sn).map(|o| m.get(&(k, o))).collect();
                    if cells.iter().any(Option::is_none) {
                        return Err(format!("a word of `%{}` partly stored", a.name));
                    }
                    let bs: Vec<B> = cells.into_iter().flatten().cloned().collect();
                    let v = spelled(&t.word(&bs, sw)?)?;
                    let p = t.addr(a, at)?;
                    t.put(format!("store i{sw} {v}, ptr {p}, align 1"))?;
                    at += sn;
                }
                continue;
            }
            _ => return Err(format!("`%{}` read or written at two widths", a.name)),
        };
        let n = w / 8;
        for at in (0..a.size).step_by(n as usize) {
            let cells: Vec<Option<&B>> = (at..at + n).map(|o| m.get(&(k, o))).collect();
            if !cells.iter().any(|c| put(*c)) {
                continue;
            }
            if cells.iter().any(Option::is_none) {
                return Err(format!("a word of `%{}` partly stored", a.name));
            }
            let bs: Vec<B> = cells.into_iter().flatten().cloned().collect();
            let v = spelled(&t.word(&bs, w)?)?;
            let p = t.addr(a, at)?;
            t.put(format!("store i{w} {v}, ptr {p}, align 1"))?;
        }
    }
    Ok(())
}

/// Is each 4-byte word of array `k` either untouched or one `i32` stored
/// value's bytes in order?
fn whole32(m: &Mem, k: usize, size: u32) -> bool {
    size.is_multiple_of(4)
        && (0..size / 4).all(|j| {
            let c: Vec<Option<&B>> = (0..4).map(|i| m.get(&(k, 4 * j + i))).collect();
            match c[0] {
                None => c.iter().all(Option::is_none),
                Some(B::Put(v, 32, 0)) => {
                    (1..4).all(|i| c[i] == Some(&B::Put(v.clone(), 32, i as u32)))
                }
                _ => false,
            }
        })
}
