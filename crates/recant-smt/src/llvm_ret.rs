//! The checker's reading of a function's result words (#263), written
//! apart from the lifter's (`recant_lift::parse_ret`). Trusted code, with
//! the rest of [`crate::llvm_ir`].
//!
//! A function returns one word (`ret iN v`), or several in one of the two
//! forms rustc gives a tuple or struct of words: an aggregate in registers
//! (`define { i32, i32 }`, an `insertvalue` chain from `poison`, `ret
//! { i32, i32 } %agg`), or a return slot (`define void`, the first
//! parameter `ptr ... sret([N x i8]) ... %slot`, each word a `store` at a
//! constant byte offset into the slot through `%slot` or a
//! `getelementptr inbounds nuw i8, ptr %slot, i64 K`, then `ret void`).
//! The result words are [`Term::Ret`]'s operands in field (byte offset)
//! order and [`crate::llvm_ir::Func::rets`] their widths. No load is in
//! the subset and the slot is `noalias` and write-only, so its stores are
//! seen only by the caller, after the return: they are the returned words.
//! Every field must be set exactly once and the slot covered exactly (no
//! gap, padding or overlap), all in the block that returns; any other use
//! of an aggregate or of the slot is refused.
//!
//! When `i64` is read (with no slice), a `store i64 V` into the slot is a
//! 64-bit result word (#998, `poly1305::mul_mod`'s `[40 x i8]`): the
//! two-word form (`crate::llvm_two64`) splits it into `V`'s low word and
//! its high word; the low-word form refuses it (a 64-bit return word).

use crate::llvm_ir::{Arg, Term, arg, split_top, width, width_with};
use std::collections::HashMap;

/// How a function returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One word of this width.
    Word(u32),
    /// An aggregate of words of these widths.
    Fields(Vec<u32>),
    /// A return slot: its parameter, its size in bytes, its declared `align N`
    /// (if present), and whether it is a tagged `writeonly` slot
    /// (`initializes((0, 1))` with `1 < bytes`).
    Slot(String, u32, Option<u32>, bool),
    /// `void` and no slot: the results are the stored words of arrays
    /// ([`crate::llvm_mem`]), if any.
    Nothing,
}

/// The return shape of a `define` line: `head` is its text before the
/// symbol, `first` its first parameter. The slot parameter is no input.
pub fn shape(head: &str, first: Option<&str>) -> Result<Shape, String> {
    shape_with(head, first, false)
}

/// [`shape`], accepting `i64` scalar return when `allow_64`.
pub fn shape_with(head: &str, first: Option<&str>, allow_64: bool) -> Result<Shape, String> {
    let head = head.trim_end();
    if let Some(inner) = head.strip_suffix('}') {
        let open = inner.rfind('{').ok_or("an aggregate return without `{`")?;
        let ws = inner[open + 1..]
            .split(',')
            .map(|t| width(t.trim()))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Shape::Fields(ws));
    }
    let ty = head.split_whitespace().last().unwrap_or_default();
    if ty != "void" {
        return Ok(Shape::Word(width_with(ty, allow_64)?));
    }
    let Some(p) = first.filter(|p| p.contains(" sret([")) else {
        return Ok(Shape::Nothing);
    };
    let bytes: u32 = p
        .split(" sret([")
        .nth(1)
        .and_then(|r| r.split(" x i8])").next())
        .and_then(|n| n.trim().parse().ok())
        .ok_or("malformed `sret`")?;
    let init = if let Some((_, rest)) = p.split_once(" initializes((") {
        let (inner, _) = rest.split_once("))").ok_or("malformed `initializes`")?;
        let (lo, hi) = inner.split_once(',').ok_or("malformed `initializes`")?;
        let lo: u32 = lo.trim().parse().map_err(|_| "malformed `initializes`")?;
        let hi: u32 = hi.trim().parse().map_err(|_| "malformed `initializes`")?;
        if lo >= hi || hi > bytes {
            return Err(format!(
                "invalid `initializes(({lo}, {hi}))` for {bytes} bytes"
            ));
        }
        Some((lo, hi))
    } else {
        None
    };
    let slot_align = p
        .split_once(" align ")
        .and_then(|(_, r)| r.split_whitespace().next())
        .and_then(|n| n.parse::<u32>().ok());
    let tagged =
        p.split_whitespace().any(|w| w == "writeonly") && init == Some((0, 1)) && 1 < bytes;
    let name = p
        .split_whitespace()
        .last()
        .and_then(|t| t.strip_prefix('%'))
        .ok_or("an unnamed return slot")?;
    Ok(Shape::Slot(
        name.trim_matches('"').to_string(),
        bytes,
        slot_align,
        tagged,
    ))
}

/// The result writes of the block being read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Writes {
    aggs: HashMap<String, Vec<Option<Arg>>>,
    geps: HashMap<String, u64>,
    stores: Vec<(u64, u32, Arg)>,
}

impl Writes {
    /// What result write the block holds, if any (for a refusal).
    pub(crate) fn what(&self) -> Option<&'static str> {
        match () {
            _ if !self.stores.is_empty() => Some("a store into the return slot"),
            _ if !self.geps.is_empty() => Some("a pointer into the return slot"),
            _ if !self.aggs.is_empty() => Some("a field of the returned aggregate set"),
            _ => None,
        }
    }

    /// The byte offset of pointer operand `p` (`ptr %x`) into `slot`.
    fn at(&self, p: &str, slot: &str) -> Result<u64, String> {
        let n = p
            .trim()
            .strip_prefix("ptr %")
            .map(|n| n.trim_matches('"'))
            .ok_or(format!("pointer `{p}`"))?;
        match self.geps.get(n) {
            _ if n == slot => Ok(0),
            Some(k) => Ok(*k),
            None => Err(format!("a pointer `%{n}` not into the return slot")),
        }
    }

    /// `%name = <op> <tail>` or `store <tail>` (`name` none) as a result
    /// write under `shape`: `true` when it is one.
    pub(crate) fn line(
        &mut self,
        (shape, target, two): (&Shape, crate::llvm_target::Target, bool),
        name: Option<&str>,
        op: &str,
        tail: &str,
    ) -> Result<bool, String> {
        match (shape, name, op) {
            (Shape::Fields(ws), Some(n), "insertvalue") => {
                let open = tail.find('{').ok_or("insertvalue type")?;
                let close = tail
                    .find('}')
                    .filter(|&c| c > open)
                    .ok_or("insertvalue type")?;
                let agg_ws = split_top(&tail[open + 1..close])
                    .into_iter()
                    .map(|t| width(t.trim()))
                    .collect::<Result<Vec<_>, _>>()?;
                if agg_ws != *ws {
                    return Err("insertvalue aggregate type is not the signature's".to_string());
                }
                let ps = split_top(&tail[close + 1..]);
                let [base, v, k] = ps.as_slice() else {
                    return Err("insertvalue form".to_string());
                };
                let mut fields = match base.trim() {
                    "poison" | "undef" => vec![None; ws.len()],
                    b if b.starts_with('{') && b.ends_with('}') => {
                        let elems = split_top(&b[1..b.len() - 1]);
                        if elems.len() != ws.len() {
                            return Err("insertvalue base aggregate arity mismatch".to_string());
                        }
                        let mut fs = Vec::with_capacity(ws.len());
                        let mut has_poison = false;
                        for (e, &ew) in elems.iter().zip(ws) {
                            let (et, ev) =
                                e.trim().split_once(' ').ok_or("insertvalue base field")?;
                            if width(et)? != ew {
                                return Err("insertvalue base field width is not the signature's"
                                    .to_string());
                            }
                            let ev = ev.trim();
                            if ev == "poison" {
                                has_poison = true;
                                fs.push(None);
                            } else {
                                let half = 1i128 << (ew - 1);
                                let parsed = ev
                                    .parse::<i128>()
                                    .ok()
                                    .filter(|&x| -half <= x && x < half)
                                    .ok_or_else(|| format!("insertvalue base field `{e}`"))?;
                                let mask = (1u64 << ew) - 1;
                                fs.push(Some(Arg::Int((parsed as u64) & mask)));
                            }
                        }
                        if !has_poison {
                            return Err("full-constant aggregate base without `poison`".to_string());
                        }
                        fs
                    }
                    b => {
                        let b = b.strip_prefix('%').unwrap_or(b).trim_matches('"');
                        self.aggs
                            .get(b)
                            .cloned()
                            .ok_or(format!("aggregate `{b}`"))?
                    }
                };
                let k: usize = k.trim().parse().map_err(|_| "field index")?;
                let (ty, v) = v.trim().split_once(' ').ok_or("insertvalue operand")?;
                let vw = width(ty)?;
                if ws.get(k) != Some(&vw) {
                    return Err("insertvalue field width is not the signature's".to_string());
                }
                let value = arg(v, vw)?;
                if !matches!(value, Arg::Local(_) | Arg::Int(_)) {
                    return Err(format!("insertvalue operand `{v}`"));
                }
                if fields.get_mut(k).is_none_or(|f| f.replace(value).is_some()) {
                    return Err(format!("field {k} is set twice"));
                }
                self.aggs.insert(n.to_string(), fields);
                Ok(true)
            }
            (Shape::Slot(slot, _, _, _), Some(n), "getelementptr") => {
                let rest = tail
                    .strip_prefix("inbounds nuw i8,")
                    .ok_or("a getelementptr not of bytes")?;
                let ps = split_top(rest);
                let [base, k] = ps.as_slice() else {
                    return Err("getelementptr form".to_string());
                };
                let k: u64 = target
                    .sized(k)
                    .and_then(|k| k.parse().ok())
                    .ok_or(format!("offset `{k}`"))?;
                let at = self
                    .at(base, slot)?
                    .checked_add(k)
                    .ok_or_else(|| format!("offset `{k}`"))?;
                self.geps.insert(n.to_string(), at);
                Ok(true)
            }
            (Shape::Slot(slot, _, _, _), None, "store") => {
                let ps = split_top(tail);
                let [v, p, ..] = ps.as_slice() else {
                    return Err("store form".to_string());
                };
                let (ty, v) = v.trim().split_once(' ').ok_or("store operand")?;
                let at = self.at(p, slot)?;
                let w = width_with(ty, two)?;
                self.stores.push((at, w, arg(v, w)?));
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The return `ret <tail>` under `shape`: the terminator and the
    /// result words' widths.
    pub(crate) fn ret(
        &self,
        shape: &Shape,
        tail: &str,
        allow_64: bool,
    ) -> Result<(Term, Vec<u32>), String> {
        match shape {
            Shape::Word(w) => {
                let (ty, v) = tail.trim().split_once(' ').ok_or("ret operand")?;
                if width_with(ty, allow_64)? != *w {
                    return Err("the return's width is not the signature's".to_string());
                }
                let v = arg(v, *w)?;
                if *w == 64 && !matches!(v, Arg::Local(_)) {
                    return Err(format!("64-bit return operand `{tail}`"));
                }
                Ok((Term::Ret(vec![v]), vec![*w]))
            }
            Shape::Fields(ws) => {
                let open = tail
                    .find('{')
                    .ok_or("the return's width is not the signature's")?;
                let close = tail
                    .find('}')
                    .filter(|&c| c > open)
                    .ok_or("the return's width is not the signature's")?;
                let ret_ws = split_top(&tail[open + 1..close])
                    .into_iter()
                    .map(|t| width(t.trim()))
                    .collect::<Result<Vec<_>, _>>()?;
                if ret_ws != *ws {
                    return Err("the return's width is not the signature's".to_string());
                }
                let n = tail.split_whitespace().last().unwrap_or_default();
                let n = n.strip_prefix('%').unwrap_or(n).trim_matches('"');
                let fields = self
                    .aggs
                    .get(n)
                    .ok_or(format!("returned aggregate `{n}`"))?;
                let vs = fields
                    .iter()
                    .enumerate()
                    .map(|(k, f)| f.clone().ok_or(format!("field {k} is never set")))
                    .collect::<Result<_, _>>()?;
                Ok((Term::Ret(vs), ws.clone()))
            }
            Shape::Nothing => match tail.trim() {
                "void" => Ok((Term::Ret(Vec::new()), Vec::new())),
                _ => Err("expected `ret void`".to_string()),
            },
            Shape::Slot(_, bytes, slot_align, tagged) => {
                if tail.trim() != "void" {
                    return Err("expected `ret void`".to_string());
                }
                let mut st = self.stores.clone();
                st.sort_by_key(|(at, _, _)| *at);
                let tag_local = st
                    .first()
                    .is_some_and(|(at, w, v)| *at == 0 && *w == 8 && matches!(v, Arg::Local(_)));
                let mut next = 0u64;
                for (at, w, _) in &st {
                    let size = u64::from(*w / 8);
                    if *at < next {
                        return Err(format!("the return slot's words overlap at byte {at}"));
                    }
                    let aligned_pad = *tagged
                        && tag_local
                        && next > 1
                        && size > 1
                        && *at == next.next_multiple_of(size);
                    if *at > next && !aligned_pad {
                        return Err(format!("the return slot has a gap at bytes {next}..{at}"));
                    }
                    if size == 0 || at % size != 0 {
                        return Err(format!("the return slot's word at byte {at} is misaligned"));
                    }
                    next = at + size;
                }
                let max_align = st
                    .iter()
                    .map(|(_, w, _)| u64::from(*w / 8))
                    .max()
                    .unwrap_or(0);
                let tail_pad = max_align >= 4
                    && slot_align.is_some_and(|a| u64::from(a) >= max_align)
                    && next > 0
                    && next.next_multiple_of(max_align) == u64::from(*bytes);
                if next != u64::from(*bytes) && !tail_pad {
                    return Err(format!(
                        "the return slot is not covered: {bytes} bytes, {next} written"
                    ));
                }
                let ws = st.iter().map(|(_, w, _)| *w).collect();
                Ok((Term::Ret(st.into_iter().map(|(_, _, v)| v).collect()), ws))
            }
        }
    }
}
