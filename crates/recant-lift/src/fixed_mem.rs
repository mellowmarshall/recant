//! The bytes of `crate::fixed`'s arrays (#1031) and the text the walk
//! writes. Each byte of each array is known at each point of the walk:
//! the caller's byte not yet read (`None`, a parameter's), unset (a local
//! array's before any store, or out of its lifetime), a constant, or byte
//! `k` (little-endian) of a value of the text, either read from the
//! caller (`In`: a load of the caller's bytes, unchanged) or stored
//! (`Part`). A load of bytes the walk knows is their value, written as
//! the module documentation's lines when it is no one value of the load's
//! width; at the return each byte stored is a result, stored once by the
//! module documentation's final stores. recant-smt keeps the bytes apart
//! (`llvm_fixed_mem`).

use crate::fixed_val::{Val, literal};
use std::collections::{BTreeMap, BTreeSet};

/// A byte the walk knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Byte {
    /// No byte (a local array's before its first store or its lifetime).
    Unset,
    /// A constant.
    Const(u8),
    /// Byte `k` of a value of width `w` that loaded the caller's bytes.
    In(String, u32, u32),
    /// Byte `k` of a value of width `w` that a store put here.
    Part(String, u32, u32),
}

/// An array of the walk: a parameter `dereferenceable(N)` or a local
/// `alloca [N x i8]`.
#[derive(Clone, Debug)]
pub(crate) struct Array {
    /// Its name (no `%`).
    pub(crate) name: String,
    /// Its bytes.
    pub(crate) bytes: u32,
    /// An `alloca`?
    pub(crate) local: bool,
    /// A `readonly` parameter?
    pub(crate) readonly: bool,
    /// A `writeonly` parameter?
    pub(crate) writeonly: bool,
    /// A tagged `writeonly` `sret` slot with `initializes((0, 1))` (`1 < bytes`)?
    pub(crate) tagged: bool,
    /// The widths of the loads and stores the walk ran on it.
    pub(crate) widths: BTreeSet<u32>,
}

/// The bytes of every array, by array and offset.
pub(crate) type Cells = Vec<Vec<Option<Byte>>>;

/// The most lines the walk writes.
pub(crate) const MAX_LINES: usize = 16_384;

/// The text written: blocks (label, numbered lines), the names made.
#[derive(Default)]
pub(crate) struct Out {
    pub(crate) blocks: Vec<(String, Vec<(usize, String)>)>,
    fresh: usize,
    lines: usize,
    /// The target's index type (`i32`, `i64`).
    pub(crate) index: &'static str,
    /// Recorded store widths by `(array, offset)` for mixed-width `writeonly` slots.
    pub(crate) store_widths: BTreeMap<(usize, u32), u32>,
    pub(crate) tag_phis: BTreeMap<String, (String, String)>,
    pub(crate) tagged_joins: BTreeMap<usize, (String, String)>,
}

impl Out {
    /// No text yet, for a target of index type `index`.
    pub(crate) fn new(index: &'static str) -> Self {
        Out {
            index,
            ..Out::default()
        }
    }

    /// A new name `fx.<k>`, `k` from 0 in the order made.
    pub(crate) fn name(&mut self) -> String {
        self.fresh += 1;
        format!("fx.{}", self.fresh - 1)
    }

    /// Write `line` (rustc's line `n`) at the end of the last block.
    pub(crate) fn emit(&mut self, n: usize, line: String) -> Result<(), String> {
        self.lines += 1;
        if self.lines > MAX_LINES {
            return Err(format!("more than {MAX_LINES} lines written"));
        }
        let b = self.blocks.last_mut().ok_or("a line before any block")?;
        b.1.push((n, format!("  {line}")));
        Ok(())
    }

    /// Open block `label`.
    pub(crate) fn open(&mut self, label: String) {
        self.blocks.push((label, Vec::new()));
    }

    /// The label of the last block.
    pub(crate) fn last(&self) -> String {
        self.blocks.last().map(|b| b.0.clone()).unwrap_or_default()
    }

    /// The address of byte `off` of `a`: `%a` itself at 0, else a new
    /// `getelementptr inbounds nuw i8` line.
    fn address(&mut self, n: usize, a: &Array, off: u32) -> Result<String, String> {
        if off == 0 {
            return Ok(format!("%{}", a.name));
        }
        let p = self.name();
        let ix = self.index;
        let line = format!(
            "%{p} = getelementptr inbounds nuw i8, ptr %{}, {ix} {off}",
            a.name
        );
        self.emit(n, line)?;
        Ok(format!("%{p}"))
    }

    /// Byte `b` as one `i8` operand: a constant, a value of width 8, or a
    /// byte of a wider value by `lshr` (byte 1 on) and `trunc`.
    fn byte8(&mut self, n: usize, b: &Byte) -> Result<String, String> {
        let (v, w, k) = match b {
            Byte::Const(c) => return Ok(literal(u64::from(*c), 8)),
            Byte::In(v, w, k) | Byte::Part(v, w, k) => (v, *w, *k),
            Byte::Unset => return Err("a byte no store set".into()),
        };
        if w == 128 {
            return Err("a byte of an `i128` value".into());
        }
        if w == 8 {
            return Ok(v.clone());
        }
        let mut src = v.clone();
        if k > 0 {
            let l = self.name();
            self.emit(n, format!("%{l} = lshr i{w} {v}, {}", 8 * k))?;
            src = format!("%{l}");
        }
        let t = self.name();
        self.emit(n, format!("%{t} = trunc i{w} {src} to i8"))?;
        Ok(format!("%{t}"))
    }

    /// The value of `bytes` (little-endian) as one word of width `w`: a
    /// constant when every byte is one; the value itself when the bytes
    /// are bytes `0..` of one value of width `w`; else each byte not
    /// constant, in order, as an `i8` (`byte8`), `zext` to `w`, `shl` by
    /// its offset (byte 1 on), `or` into the word so far; then the
    /// constant bytes by one `or` when any is not 0.
    pub(crate) fn value(&mut self, n: usize, bytes: &[Byte], w: u32) -> Result<Val, String> {
        if bytes.iter().all(|b| matches!(b, Byte::Const(_))) {
            if w == 128 {
                let k = bytes.iter().enumerate().fold(0u128, |acc, (i, b)| match b {
                    Byte::Const(c) => acc | u128::from(*c) << (8 * i),
                    _ => acc,
                });
                return Ok(Val::Int128(k));
            }
            let k = bytes.iter().enumerate().fold(0u64, |acc, (i, b)| match b {
                Byte::Const(c) => acc | u64::from(*c) << (8 * i),
                _ => acc,
            });
            return Ok(Val::Int(k, w));
        }
        let whole = |(i, b): (usize, &Byte)| match (b, &bytes[0]) {
            (Byte::In(v, x, k) | Byte::Part(v, x, k), Byte::In(f, _, _) | Byte::Part(f, _, _)) => {
                v == f && *x == w && *k as usize == i
            }
            _ => false,
        };
        if bytes.iter().enumerate().all(whole) {
            let (Byte::In(v, ..) | Byte::Part(v, ..)) = &bytes[0] else {
                return Err("no value".into());
            };
            return Ok(Val::Data(v.clone(), w));
        }
        if w == 128 {
            return Err("a partial `i128` load".into());
        }
        if w == 8 {
            return Ok(Val::Data(self.byte8(n, &bytes[0])?, 8));
        }
        let (mut acc, mut konst) = (None::<String>, 0u64);
        for (i, b) in bytes.iter().enumerate() {
            if let Byte::Const(c) = b {
                konst |= u64::from(*c) << (8 * i);
                continue;
            }
            let byte = self.byte8(n, b)?;
            let z = self.name();
            self.emit(n, format!("%{z} = zext i8 {byte} to i{w}"))?;
            let mut piece = format!("%{z}");
            if i > 0 {
                let s = self.name();
                self.emit(n, format!("%{s} = shl i{w} {piece}, {}", 8 * i))?;
                piece = format!("%{s}");
            }
            acc = Some(match acc {
                None => piece,
                Some(a) => {
                    let o = self.name();
                    self.emit(n, format!("%{o} = or i{w} {a}, {piece}"))?;
                    format!("%{o}")
                }
            });
        }
        let mut acc = acc.ok_or("no byte")?;
        if konst != 0 {
            let o = self.name();
            self.emit(n, format!("%{o} = or i{w} {acc}, {}", literal(konst, w)))?;
            acc = format!("%{o}");
        }
        Ok(Val::Data(acc, w))
    }
}

/// `len` bytes at `off` of `a`, or the refusal of an access past it.
pub(crate) fn inside(a: &Array, off: i64, len: u32) -> Result<std::ops::Range<usize>, String> {
    let end = off + i64::from(len);
    if off < 0 || end > i64::from(a.bytes) {
        return Err(format!(
            "an access of {len} bytes at offset {off} of `%{}`, past its {} bytes",
            a.name, a.bytes
        ));
    }
    Ok(off as usize..end as usize)
}

/// A load of width `w` at byte `off` of constant global table `(name, bytes)`.
pub(crate) fn table_load((name, bytes): (&str, &[u8]), off: i64, w: u32) -> Result<Val, String> {
    if w == 128 {
        return Err(format!("a load of `i128` from `@{name}`, no local array"));
    }
    let len = w / 8;
    let end = off
        .checked_add(i64::from(len))
        .ok_or_else(|| "a pointer offset overflow".to_string())?;
    if off < 0 || end > bytes.len() as i64 {
        return Err(format!(
            "an access of {len} bytes at offset {off} of `@{name}`, past its {} bytes",
            bytes.len()
        ));
    }
    let k = bytes[off as usize..end as usize]
        .iter()
        .enumerate()
        .fold(0u64, |acc, (i, &b)| acc | u64::from(b) << (8 * i));
    Ok(Val::Int(k, w))
}

/// `llvm.memcpy` of `len` bytes from constant global table `(name, bytes)` at
/// `soff` into array `dst` at `doff`.
pub(crate) fn copy_table(
    (cells, arrays): (&mut Cells, &[Array]),
    (dst, doff): (usize, i64),
    (name, bytes): (&str, &[u8]),
    (soff, len): (i64, u32),
) -> Result<(), String> {
    let d = &arrays[dst];
    if d.readonly {
        return Err(format!("a copy into `%{}`, which is `readonly`", d.name));
    }
    let end = soff
        .checked_add(i64::from(len))
        .ok_or_else(|| "a pointer offset overflow".to_string())?;
    if soff < 0 || end > bytes.len() as i64 {
        return Err(format!(
            "an access of {len} bytes at offset {soff} of `@{name}`, past its {} bytes",
            bytes.len()
        ));
    }
    let to = inside(d, doff, len)?;
    for (c, &b) in cells[dst][to]
        .iter_mut()
        .zip(&bytes[soff as usize..end as usize])
    {
        *c = Some(Byte::Const(b));
    }
    Ok(())
}

/// A load of width `w` at byte `off` of array `k`, defining `def` (its
/// name in the text): the caller's bytes by a load line, else the bytes'
/// value ([`Out::value`]).
pub(crate) fn load(
    (out, n): (&mut Out, usize),
    (cells, arrays): (&mut Cells, &mut [Array]),
    (k, off, w): (usize, i64, u32),
    def: &str,
) -> Result<Val, String> {
    let a = &mut arrays[k];
    let at = inside(a, off, w / 8)?;
    if a.writeonly {
        return Err(format!("a load of `%{}`, which is `writeonly`", a.name));
    }
    if w == 128 {
        if !a.local {
            return Err(format!(
                "a load of `i128` from `%{}`, no local array",
                a.name
            ));
        }
        if off % 8 != 0 {
            return Err(format!(
                "a misaligned `i128` access at offset {off} of `%{}`",
                a.name
            ));
        }
    }
    a.widths.insert(w);
    let bytes: Vec<Option<Byte>> = cells[k][at.clone()].to_vec();
    if bytes.iter().all(Option::is_none) {
        let p = out.address(n, a, at.start as u32)?;
        out.emit(n, format!("%{def} = load i{w}, ptr {p}, align 1"))?;
        for (i, c) in cells[k][at].iter_mut().enumerate() {
            *c = Some(Byte::In(format!("%{def}"), w, i as u32));
        }
        return Ok(Val::Data(format!("%{def}"), w));
    }
    let known: Option<Vec<Byte>> = bytes.into_iter().collect();
    let known = known.ok_or_else(|| format!("a load of `%{}` partly read before", a.name))?;
    if known.contains(&Byte::Unset) {
        return Err(format!("a load of a byte of `%{}` no store set", a.name));
    }
    out.value(n, &known, w)
}

/// A store of `v` (width `w`) at byte `off` of array `k`.
pub(crate) fn store(
    out: &mut Out,
    (cells, arrays): (&mut Cells, &mut [Array]),
    (k, off, w): (usize, i64, u32),
    v: &Val,
) -> Result<(), String> {
    let a = &mut arrays[k];
    let at = inside(a, off, w / 8)?;
    if a.readonly {
        return Err(format!("a store into `%{}`, which is `readonly`", a.name));
    }
    if w == 128 {
        if !a.local {
            return Err(format!(
                "a store of `i128` into `%{}`, no local array",
                a.name
            ));
        }
        if off % 8 != 0 {
            return Err(format!(
                "a misaligned `i128` access at offset {off} of `%{}`",
                a.name
            ));
        }
    }
    a.widths.insert(w);
    if a.writeonly {
        for o in at.start as u32..at.end as u32 {
            out.store_widths.remove(&(k, o));
        }
        out.store_widths.insert((k, at.start as u32), w);
    }
    for (i, c) in cells[k][at].iter_mut().enumerate() {
        *c = Some(match v {
            Val::Int(x, _) if w <= 64 => Byte::Const((x >> (8 * i)) as u8),
            Val::Int128(x) if w == 128 => Byte::Const((x >> (8 * i)) as u8),
            Val::Data(t, _) => Byte::Part(t.clone(), w, i as u32),
            Val::Ptr(..) | Val::Table(..) | Val::Null => return Err("a store of a pointer".into()),
            Val::Undef => return Err(crate::fixed_val::UNDEF.into()),
            _ => return Err(format!("a store of width `i{w}` with mismatched value")),
        });
    }
    Ok(())
}

/// `llvm.memset`: `len` bytes `b` at `off` of array `k`.
pub(crate) fn fill(
    (cells, arrays): (&mut Cells, &[Array]),
    (k, off): (usize, i64),
    (len, b): (u32, u8),
) -> Result<(), String> {
    let a = &arrays[k];
    if a.readonly {
        return Err(format!("a fill of `%{}`, which is `readonly`", a.name));
    }
    for c in &mut cells[k][inside(a, off, len)?] {
        *c = Some(Byte::Const(b));
    }
    Ok(())
}

/// `llvm.memcpy`: `len` bytes from `src` to `dst` (array, offset), two
/// arrays; each byte copied must be set (a value read from the caller is
/// then a stored byte of the destination). A caller's byte the walk has
/// not read (#1025: `encrypt_block` copies `%plaintext` into its state)
/// is read here, in offset order, by `%fx.<j> = load i8, ptr A, align 1`
/// (`A` as a load's), and is that value's byte in both arrays.
pub(crate) fn copy(
    (out, n): (&mut Out, usize),
    (cells, arrays): (&mut Cells, &mut [Array]),
    (dst, src): ((usize, i64), (usize, i64)),
    len: u32,
) -> Result<(), String> {
    let (d, s) = (&arrays[dst.0], &arrays[src.0]);
    if dst.0 == src.0 {
        return Err(format!("a copy within `%{}`", d.name));
    }
    if d.readonly {
        return Err(format!("a copy into `%{}`, which is `readonly`", d.name));
    }
    if s.writeonly {
        return Err(format!("a load of `%{}`, which is `writeonly`", s.name));
    }
    let from = inside(s, src.1, len)?;
    let to = inside(d, dst.1, len)?;
    let (mut bytes, mut read) = (Vec::new(), false);
    for at in from {
        if cells[src.0][at].is_none() {
            read = true;
            if s.writeonly {
                return Err(format!("a load of `%{}`, which is `writeonly`", s.name));
            }
            let p = out.address(n, s, at as u32)?;
            let v = out.name();
            out.emit(n, format!("%{v} = load i8, ptr {p}, align 1"))?;
            cells[src.0][at] = Some(Byte::In(format!("%{v}"), 8, 0));
        }
        match &cells[src.0][at] {
            None | Some(Byte::Unset) => {
                return Err(format!(
                    "a copy of a byte of `%{}` the walk does not know",
                    s.name
                ));
            }
            Some(Byte::In(v, w, k)) => bytes.push(Byte::Part(v.clone(), *w, *k)),
            Some(b) => bytes.push(b.clone()),
        }
    }
    for (c, b) in cells[dst.0][to].iter_mut().zip(bytes) {
        *c = Some(b);
    }
    if read {
        arrays[src.0].widths.insert(8);
    }
    Ok(())
}

/// The final stores at the return: each parameter array the function
/// writes, in parameter order, each word of its width in offset order
/// that holds a stored byte, as `store iW v, ptr p, align 1`. The width:
/// the one width of the loads and stores the walk ran on it; with none,
/// 32 when every word written is one `i32` value's bytes in order, else 8;
/// two widths are refused. A word partly stored is refused.
pub(crate) fn finals(
    out: &mut Out,
    n: usize,
    cells: &Cells,
    arrays: &[Array],
) -> Result<(), String> {
    for (k, a) in arrays.iter().enumerate().filter(|(_, a)| !a.local) {
        let stored = |c: &Option<Byte>| !matches!(c, None | Some(Byte::In(..)));
        if !cells[k].iter().any(stored) {
            continue;
        }
        if let Some((la, lb)) = out.tagged_joins.get(&k) {
            let valid_tag = matches!(
                &cells[k][0],
                Some(Byte::Part(tag_var, 8, 0))
                    if out.tag_phis.get(tag_var) == Some(&(la.clone(), lb.clone()))
            );
            if !valid_tag {
                return Err(format!(
                    "tagged return slot `%{}` lacks a distinct branch tag",
                    a.name
                ));
            }
        }
        let w = match a.widths.iter().copied().collect::<Vec<u32>>().as_slice() {
            [w] => *w,
            [] if words32(&cells[k]) => 32,
            [] => 8,
            _ if a.writeonly => {
                let mut at = 0u32;
                while at < a.bytes {
                    if (at..a.bytes).all(|o| !stored(&cells[k][o as usize])) {
                        break;
                    }
                    if a.tagged
                        && out.tagged_joins.contains_key(&k)
                        && !stored(&cells[k][at as usize])
                    {
                        let next_at = (at + 1..a.bytes)
                            .find(|&o| stored(&cells[k][o as usize]))
                            .unwrap_or(a.bytes);
                        let valid_pad = out.store_widths.get(&(k, next_at)).is_some_and(|&sw| {
                            let sn = sw / 8;
                            at > 1 && sn > 1 && at.next_multiple_of(sn) == next_at
                        });
                        if valid_pad {
                            at = next_at;
                            continue;
                        }
                        return Err(format!("a word of `%{}` partly stored", a.name));
                    }
                    let Some(&sw) = out.store_widths.get(&(k, at)) else {
                        return Err(format!("a word of `%{}` partly stored", a.name));
                    };
                    let sn = sw / 8;
                    if sn == 0 || !at.is_multiple_of(sn) || at + sn > a.bytes {
                        return Err(format!("a word of `%{}` partly stored", a.name));
                    }
                    let word = &cells[k][at as usize..(at + sn) as usize];
                    let bytes: Option<Vec<Byte>> = word.iter().cloned().collect();
                    let bytes =
                        bytes.ok_or_else(|| format!("a word of `%{}` partly stored", a.name))?;
                    let v = crate::fixed_val::text(&out.value(n, &bytes, sw)?)?;
                    let p = out.address(n, a, at)?;
                    out.emit(n, format!("store i{sw} {v}, ptr {p}, align 1"))?;
                    at += sn;
                }
                continue;
            }
            _ => return Err(format!("`%{}` read or written at two widths", a.name)),
        };
        for at in (0..a.bytes as usize).step_by(w as usize / 8) {
            let word = &cells[k][at..at + w as usize / 8];
            if !word.iter().any(stored) {
                continue;
            }
            let bytes: Option<Vec<Byte>> = word.iter().cloned().collect();
            let bytes = bytes.ok_or_else(|| format!("a word of `%{}` partly stored", a.name))?;
            let v = crate::fixed_val::text(&out.value(n, &bytes, w)?)?;
            let p = out.address(n, a, at as u32)?;
            out.emit(n, format!("store i{w} {v}, ptr {p}, align 1"))?;
        }
    }
    Ok(())
}

/// Is every 4-byte word of `cells` that holds a stored byte one `i32`
/// value's bytes in order?
fn words32(cells: &[Option<Byte>]) -> bool {
    cells.len().is_multiple_of(4)
        && cells.chunks(4).all(|word| match &word[0] {
            None => word.iter().all(Option::is_none),
            Some(Byte::Part(v, 32, 0)) => word.iter().enumerate().all(
                |(i, c)| matches!(c, Some(Byte::Part(x, 32, k)) if x == v && *k as usize == i),
            ),
            _ => false,
        })
}
