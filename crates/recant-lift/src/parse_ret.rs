//! The lifter's reading of a function's results (#263): a word
//! (`ret iN v`), or several words, in the two forms rustc gives a tuple or
//! struct of words at `-C opt-level=1`:
//! - **an aggregate in registers** (two words: `define { i32, i32 }`):
//!   an `insertvalue` chain from `poison` sets each field, and
//!   `ret { i32, i32 } %agg` returns it;
//! - **a return slot** (three words or more: `define void`, the first
//!   parameter `ptr ... sret([N x i8]) ... %_0`): each word is a `store`
//!   into the slot at a constant byte offset (`%_0`, or a
//!   `getelementptr inbounds nuw i8, ptr %_0, i64 K`), and `ret void`.
//!
//! In the two-word reading (`crate::two64`, #998) a `store i64` into the
//! slot at a multiple of 8 bytes writes two words: its low word at the
//! byte, its high word 4 bytes on (`poly1305::mul_mod`'s `[40 x i8]`
//! result).
//!
//! Either way the result words are the [`Term::Ret`] operands in field
//! (byte offset) order, and [`crate::llvm::Function::rets`] their widths.
//! The writes are values only: no other memory operation is read, the
//! slot is `noalias` and write-only, so folding its stores into the
//! return changes nothing a caller sees. Refused: a field never set, a
//! field set twice, a slot with a gap, padding or an overlap, an
//! aggregate or slot write outside the block that returns, and any other
//! use of an aggregate or of the slot.

use crate::error::Error;
use crate::llvm::{Operand, Term};
use crate::parse::{Open, Reader, last_two, parts};
use crate::two64_groups::Wide;
use std::collections::HashMap;

/// How the signature returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// `iN`.
    Word(u32),
    /// `{ iN, ... }`, the fields' widths.
    Fields(Vec<u32>),
    /// `void` with a return slot: the slot parameter, its bytes, its declared
    /// `align N` (if present), and whether it is a tagged `writeonly` slot
    /// (`initializes((0, 1))` with `1 < bytes`).
    Slot(String, u32, Option<u32>, bool),
    /// `void` with no return slot: the results are the stored words
    /// (`crate::memory`), if any.
    Nothing,
}

/// The result writes of the block being read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Writes {
    /// Each aggregate value: its fields so far.
    aggs: HashMap<String, Vec<Option<Operand>>>,
    /// Each pointer into the slot: its byte offset.
    geps: HashMap<String, u32>,
    /// Each store into the slot: byte offset, width, alignment in bytes, word.
    stores: Vec<(u32, u32, u32, Operand)>,
    /// Largest field byte alignment stored into the slot (8 for `store i64`).
    max_align: u32,
}

impl Writes {
    /// Does the block write any result word?
    pub(crate) fn any(&self) -> bool {
        !(self.aggs.is_empty() && self.geps.is_empty() && self.stores.is_empty())
    }
}

/// `s` with its prefix `p` and the spaces after it removed.
fn after<'s>(s: &'s str, p: &str) -> Option<&'s str> {
    s.strip_prefix(p).map(str::trim_start)
}

impl Reader {
    /// The return shape of a `define` line whose text before the symbol is
    /// `head`, and the slot parameter if the first parameter `first` is one.
    pub(crate) fn shape(
        &self,
        line: usize,
        head: &str,
        first: Option<&str>,
    ) -> Result<Shape, Error> {
        let head = head.trim_end();
        if let Some(open) = head.strip_suffix('}').and_then(|h| h.rfind('{')) {
            let fields = &head[open + 1..head.len() - 1];
            let ws = parts(fields)
                .into_iter()
                .map(|t| self.ty(line, Some(t)))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Shape::Fields(ws));
        }
        let (_, ret) = last_two(head);
        if ret != Some("void") {
            if ret == Some("i64") && self.two64 {
                return Ok(Shape::Word(64));
            }
            return Ok(Shape::Word(self.ty(line, ret)?));
        }
        let slot = first.filter(|p| p.contains(" sret(["));
        let Some(p) = slot else {
            return Ok(Shape::Nothing);
        };
        let bytes = p
            .split_once(" sret([")
            .and_then(|(_, r)| r.split_once(" x i8])"))
            .and_then(|(n, _)| n.trim().parse::<u32>().ok())
            .ok_or_else(|| self.syntax(line, "malformed `sret`"))?;
        let init = if let Some((_, rest)) = p.split_once(" initializes((") {
            let (inner, _) = rest
                .split_once("))")
                .ok_or_else(|| self.syntax(line, "malformed `initializes`"))?;
            let (lo, hi) = inner
                .split_once(',')
                .ok_or_else(|| self.syntax(line, "malformed `initializes`"))?;
            let lo = lo
                .trim()
                .parse::<u32>()
                .map_err(|_| self.syntax(line, "malformed `initializes`"))?;
            let hi = hi
                .trim()
                .parse::<u32>()
                .map_err(|_| self.syntax(line, "malformed `initializes`"))?;
            if lo >= hi || hi > bytes {
                return Err(self.unsupported(
                    line,
                    format!("invalid `initializes(({lo}, {hi}))` for {bytes} bytes"),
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
        let name = last_two(p)
            .1
            .and_then(|t| t.strip_prefix('%'))
            .ok_or_else(|| self.syntax(line, "expected a named return slot"))?;
        Ok(Shape::Slot(
            name.trim_matches('"').to_string(),
            bytes,
            slot_align,
            tagged,
        ))
    }

    /// Instruction `s` as a result write into `b`: `true` when it is one.
    pub(crate) fn write(&self, line: usize, s: &str, b: &mut Open) -> Result<bool, Error> {
        let (name, rhs) = match s.split_once(" = ") {
            Some((n, r)) if n.starts_with('%') => (n[1..].trim_matches('"').to_string(), r.trim()),
            _ => (String::new(), s),
        };
        if let Some(rest) = after(rhs, "insertvalue") {
            let Shape::Fields(ws) = &self.ret else {
                return Err(self.unsupported(line, "`insertvalue` of no returned aggregate".into()));
            };
            let open = rest
                .find('{')
                .ok_or_else(|| self.syntax(line, "expected `{`"))?;
            let close = rest
                .find('}')
                .filter(|&c| c > open)
                .ok_or_else(|| self.syntax(line, "expected `{`"))?;
            let agg_ws = parts(&rest[open + 1..close])
                .into_iter()
                .map(|t| self.ty(line, Some(t)))
                .collect::<Result<Vec<_>, _>>()?;
            if agg_ws != *ws {
                return Err(
                    self.syntax(line, "`insertvalue` aggregate type is not the signature's")
                );
            }
            let ps = parts(&rest[close + 1..]);
            let [base, v, k] = ps.as_slice() else {
                return Err(self.syntax(line, "malformed `insertvalue`"));
            };
            let mut fields = match *base {
                "poison" | "undef" => vec![None; ws.len()],
                b0 if b0.starts_with('{') && b0.ends_with('}') => {
                    let elems = parts(&b0[1..b0.len() - 1]);
                    if elems.len() != ws.len() {
                        return Err(
                            self.syntax(line, "`insertvalue` base aggregate arity mismatch")
                        );
                    }
                    let mut fs = Vec::with_capacity(ws.len());
                    let mut has_poison = false;
                    for (e, &ew) in elems.iter().zip(ws) {
                        let (et, ev) = e.trim().split_once(' ').ok_or_else(|| {
                            self.syntax(line, "malformed aggregate constant field")
                        })?;
                        if self.ty(line, Some(et))? != ew {
                            return Err(self.syntax(
                                line,
                                "`insertvalue` base field width is not the signature's",
                            ));
                        }
                        let ev = ev.trim();
                        if ev == "poison" {
                            has_poison = true;
                            fs.push(None);
                        } else {
                            let half = 1i128 << (ew - 1);
                            let val = ev
                                .parse::<i128>()
                                .ok()
                                .filter(|&x| -half <= x && x < half)
                                .ok_or_else(|| {
                                    self.unsupported(line, format!("aggregate base field `{e}`"))
                                })?;
                            fs.push(Some(Operand::Const(val as u32 & crate::ops::mask(ew))));
                        }
                    }
                    if !has_poison {
                        return Err(self.unsupported(
                            line,
                            "full-constant aggregate base without `poison`".into(),
                        ));
                    }
                    fs
                }
                b0 => b
                    .writes
                    .aggs
                    .get(b0.trim_start_matches('%').trim_matches('"'))
                    .cloned()
                    .ok_or_else(|| self.unsupported(line, format!("aggregate `{b0}`")))?,
            };
            let k: usize = k.parse().map_err(|_| self.syntax(line, "field index"))?;
            let (vw, v) = self.typed(line, v)?;
            if !matches!(v, Operand::Local(_) | Operand::Const(_)) {
                return Err(self.unsupported(line, format!("`insertvalue` operand `{v:?}`")));
            }
            if ws.get(k) != Some(&vw) {
                return Err(self.syntax(line, "`insertvalue` field width is not the signature's"));
            }
            if fields.get_mut(k).is_none_or(|f| f.replace(v).is_some()) {
                return Err(self.unsupported(line, format!("field {k} set twice")));
            }
            b.writes.aggs.insert(name, fields);
            return Ok(true);
        }
        let Shape::Slot(slot, _, _, _) = &self.ret else {
            return Ok(false);
        };
        let ptr =
            |p: &str| -> Result<u32, Error> {
                let p = after(p, "ptr")
                    .and_then(|p| p.strip_prefix('%'))
                    .map(|p| p.trim_matches('"'))
                    .ok_or_else(|| self.syntax(line, "expected `ptr %name`"))?;
                match b.writes.geps.get(p) {
                    _ if p == slot => Ok(0),
                    Some(k) => Ok(*k),
                    None => Err(self
                        .unsupported(line, format!("a pointer `%{p}` not into the return slot"))),
                }
            };
        if let Some(rest) = after(rhs, "getelementptr inbounds nuw i8,") {
            let ps = parts(rest);
            let [base, k] = ps.as_slice() else {
                return Err(self.syntax(line, "malformed `getelementptr`"));
            };
            let at = ptr(base)?;
            let k = after(k, self.target.index())
                .and_then(|k| k.parse::<u32>().ok())
                .ok_or_else(|| self.unsupported(line, format!("offset `{k}`")))?;
            let sum = at
                .checked_add(k)
                .ok_or_else(|| self.unsupported(line, format!("offset `{k}`")))?;
            b.writes.geps.insert(name, sum);
            return Ok(true);
        }
        if let Some(rest) = after(rhs, "store") {
            let ps = parts(rest);
            let [v, p, ..] = ps.as_slice() else {
                return Err(self.syntax(line, "malformed `store`"));
            };
            if self.two64 && v.trim_start().starts_with("i64 ") {
                // a two-word `i64` (#998): its low word, then its high word
                let tok = v.split_whitespace().last().unwrap_or_default();
                let wide = match tok.strip_prefix('%') {
                    Some(n) => Some(Wide::Local(n.trim_matches('"').to_string())),
                    None => tok.parse::<i64>().ok().map(|k| Wide::Const(k as u64)),
                };
                let wide = wide
                    .ok_or_else(|| self.unsupported(line, format!("64-bit store operand `{v}`")))?;
                let at = ptr(p)?;
                if at % 8 != 0 {
                    let why = format!("a 64-bit return slot word at byte {at} (misaligned)");
                    return Err(self.unsupported(line, why));
                }
                b.writes.stores.push((at, 32, 8, wide.lo()));
                b.writes.stores.push((at + 4, 32, 4, wide.hi()));
                b.writes.max_align = b.writes.max_align.max(8);
                return Ok(true);
            }
            let (w, v) = self.typed(line, v)?;
            let at = ptr(p)?;
            b.writes.stores.push((at, w, w / 8, v));
            b.writes.max_align = b.writes.max_align.max(w / 8);
            return Ok(true);
        }
        Ok(false)
    }

    /// The return `ret <rest>` of block `b`, and the result words' widths.
    pub(crate) fn ret(&self, line: usize, rest: &str, b: &Open) -> Result<(Term, Vec<u32>), Error> {
        match &self.ret {
            Shape::Word(64) if self.two64 => {
                let (ty, tok) = rest
                    .trim()
                    .split_once(' ')
                    .ok_or_else(|| self.syntax(line, "malformed `ret`"))?;
                if ty != "i64" {
                    return Err(self.syntax(line, "the return's width is not the signature's"));
                }
                let n = tok
                    .trim()
                    .strip_prefix('%')
                    .map(|n| n.trim_matches('"'))
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| {
                        self.unsupported(line, format!("64-bit return operand `{rest}`"))
                    })?;
                Ok((
                    Term::Ret(vec![
                        Operand::Local(format!("{n}.lo")),
                        Operand::Local(format!("{n}.hi")),
                    ]),
                    vec![32, 32],
                ))
            }
            Shape::Word(w) => {
                if self.two64 && rest.trim_start().starts_with("i64 ") {
                    return Err(self.syntax(line, "the return's width is not the signature's"));
                }
                let (tw, v) = self.typed(line, rest)?;
                if tw != *w {
                    return Err(self.syntax(line, "the return's width is not the signature's"));
                }
                Ok((Term::Ret(vec![v]), vec![*w]))
            }
            Shape::Fields(ws) => {
                let open = rest
                    .find('{')
                    .ok_or_else(|| self.syntax(line, "the return's type is not the signature's"))?;
                let close = rest
                    .find('}')
                    .filter(|&c| c > open)
                    .ok_or_else(|| self.syntax(line, "the return's type is not the signature's"))?;
                let ret_ws = parts(&rest[open + 1..close])
                    .into_iter()
                    .map(|t| self.ty(line, Some(t)))
                    .collect::<Result<Vec<_>, _>>()?;
                if ret_ws != *ws {
                    return Err(self.syntax(line, "the return's width is not the signature's"));
                }
                let name = last_two(rest).1.unwrap_or_default();
                let fields = b
                    .writes
                    .aggs
                    .get(name.trim_start_matches('%').trim_matches('"'))
                    .ok_or_else(|| {
                        self.unsupported(line, format!("returned aggregate `{name}`"))
                    })?;
                let vs = fields
                    .iter()
                    .enumerate()
                    .map(|(k, f)| {
                        f.clone()
                            .ok_or_else(|| self.unsupported(line, format!("field {k} never set")))
                    })
                    .collect::<Result<_, _>>()?;
                Ok((Term::Ret(vs), ws.clone()))
            }
            Shape::Nothing => {
                if rest.trim() != "void" {
                    return Err(self.syntax(line, "expected `ret void`"));
                }
                Ok((Term::Ret(Vec::new()), Vec::new()))
            }
            Shape::Slot(_, bytes, slot_align, tagged) => {
                if rest.trim() != "void" {
                    return Err(self.syntax(line, "expected `ret void`"));
                }
                let mut st = b.writes.stores.clone();
                st.sort_by_key(|(at, _, _, _)| *at);
                let tag_local = st.first().is_some_and(|(at, w, _, v)| {
                    *at == 0 && *w == 8 && matches!(v, Operand::Local(_))
                });
                let mut next: u32 = 0;
                for (at, w, align, _) in &st {
                    let size = *w / 8;
                    let aligned_pad = *tagged
                        && tag_local
                        && next > 1
                        && *align > 1
                        && *at == next.next_multiple_of(*align);
                    if (*at != next && !aligned_pad) || *w < 8 || at % size != 0 {
                        return Err(self.unsupported(
                            line,
                            format!(
                                "a return slot word at byte {at} (a gap, padding or an overlap)"
                            ),
                        ));
                    }
                    next = at + size;
                }
                let tail_pad = b.writes.max_align >= 4
                    && slot_align.is_some_and(|a| a >= b.writes.max_align)
                    && next > 0
                    && next.next_multiple_of(b.writes.max_align) == *bytes;
                if next != *bytes && !tail_pad {
                    return Err(self.unsupported(
                        line,
                        format!("a return slot of {bytes} bytes with {next} written"),
                    ));
                }
                let ws = st.iter().map(|(_, w, _, _)| *w).collect();
                Ok((
                    Term::Ret(st.into_iter().map(|(_, _, _, v)| v).collect()),
                    ws,
                ))
            }
        }
    }
}
