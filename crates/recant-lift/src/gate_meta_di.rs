//! Byte-cursor scanner and debug-info metadata node checks (`#582`, `#594`),
//! written apart from `recant_smt::llvm_gate_meta`.

use crate::gate_define::number;
use std::collections::{HashMap, HashSet};

const SCOPE_HEADS: [&str; 3] = ["!DISubprogram", "!DILexicalBlock", "!DILexicalBlockFile"];
const TYPE_HEADS: [&str; 3] = ["!DIDerivedType", "!DICompositeType", "!DISubroutineType"];
const ENCODINGS: [&str; 5] = [
    "DW_ATE_unsigned",
    "DW_ATE_signed",
    "DW_ATE_boolean",
    "DW_ATE_float",
    "DW_ATE_UTF",
];

pub(crate) fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-$._".contains(&b)
}

pub(crate) struct Sc<'a> {
    pub(crate) s: &'a str,
    pub(crate) i: usize,
}

impl<'a> Sc<'a> {
    pub(crate) fn new(s: &'a str) -> Self {
        Self { s, i: 0 }
    }
    pub(crate) fn ws(&mut self) {
        while self.s.as_bytes().get(self.i) == Some(&b' ') {
            self.i += 1;
        }
    }
    pub(crate) fn done(&mut self) -> bool {
        self.ws();
        self.i == self.s.len()
    }
    pub(crate) fn attempt(&mut self, f: impl FnOnce(&mut Self) -> bool) -> bool {
        let save = self.i;
        let ok = f(self);
        if !ok {
            self.i = save;
        }
        ok
    }
    pub(crate) fn ch(&mut self, c: u8) -> bool {
        self.ws();
        let hit = self.s.as_bytes().get(self.i) == Some(&c);
        self.i += usize::from(hit);
        hit
    }
    pub(crate) fn eat(&mut self, lit: &str) -> bool {
        self.ws();
        let hit = self.s[self.i..].starts_with(lit);
        if hit {
            self.i += lit.len();
        }
        hit
    }
    pub(crate) fn word(&mut self) -> Option<&'a str> {
        self.ws();
        let b = self.s.as_bytes();
        let first = *b.get(self.i)?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        let n = b[self.i..]
            .iter()
            .take_while(|x| x.is_ascii_alphanumeric() || **x == b'_')
            .count();
        let out = &self.s[self.i..self.i + n];
        self.i += n;
        Some(out)
    }
    pub(crate) fn field_key(&mut self) -> Option<&'a str> {
        self.ws();
        let b = self.s.as_bytes();
        let first = *b.get(self.i)?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        let n = b[self.i..]
            .iter()
            .take_while(|x| x.is_ascii_alphanumeric() || **x == b'_')
            .count();
        let out = &self.s[self.i..self.i + n];
        self.i += n;
        if b.get(self.i) != Some(&b':') {
            return None;
        }
        self.i += 1;
        Some(out)
    }
    pub(crate) fn word_is(&mut self, want: &str) -> bool {
        self.attempt(|c| c.word() == Some(want))
    }
    pub(crate) fn bang_ident(&mut self) -> Option<&'a str> {
        self.ws();
        let b = self.s.as_bytes();
        if b.get(self.i) != Some(&b'!') {
            return None;
        }
        let n = b[self.i + 1..]
            .iter()
            .take_while(|x| name_byte(**x))
            .count();
        if n == 0 || b.get(self.i + 1 + n) == Some(&b'"') {
            return None;
        }
        let out = &self.s[self.i + 1..self.i + 1 + n];
        self.i += 1 + n;
        Some(out)
    }
    pub(crate) fn meta_num(&mut self) -> Option<&'a str> {
        let save = self.i;
        let id = self.bang_ident().filter(|s| number(s));
        if id.is_none() {
            self.i = save;
        }
        id
    }
    pub(crate) fn quoted(&mut self) -> bool {
        self.ws();
        if self.s.as_bytes().get(self.i) != Some(&b'"') {
            return false;
        }
        let Some(end) = self.s[self.i + 1..].find('"') else {
            return false;
        };
        self.i += 2 + end;
        true
    }
    pub(crate) fn meta_str(&mut self) -> Option<&'a str> {
        self.ws();
        if !self.s[self.i..].starts_with("!\"") {
            return None;
        }
        let end = self.s[self.i + 2..].find('"')?;
        let inner = &self.s[self.i + 2..self.i + 2 + end];
        self.i += 3 + end;
        Some(inner)
    }
    pub(crate) fn num_tok(&mut self) -> Option<&'a str> {
        self.ws();
        let b = self.s.as_bytes();
        let first = *b.get(self.i)?;
        if !(first.is_ascii_digit() || first == b'-' || first == b'+') {
            return None;
        }
        let n = 1 + b[self.i + 1..]
            .iter()
            .take_while(|x| x.is_ascii_alphanumeric() || b".+-_".contains(x))
            .count();
        let out = &self.s[self.i..self.i + n];
        self.i += n;
        Some(out)
    }
    pub(crate) fn uint_max(&mut self, max: u64) -> bool {
        self.attempt(|c| {
            c.num_tok().is_some_and(|s| {
                !s.is_empty()
                    && s.bytes().all(|b| b.is_ascii_digit())
                    && (s == "0" || !s.starts_with('0'))
                    && s.parse::<u64>().is_ok_and(|v| v <= max)
            })
        })
    }
    pub(crate) fn sint_bits(&mut self, bits: u32) -> bool {
        self.attempt(|c| {
            c.num_tok().is_some_and(|s| {
                let d = s.strip_prefix('-').unwrap_or(s);
                let lim = 1i128 << (bits - 1);
                !d.is_empty()
                    && d.bytes().all(|b| b.is_ascii_digit())
                    && ((d == "0" && s == "0") || !d.starts_with('0'))
                    && s.parse::<i128>().is_ok_and(|v| v >= -lim && v < lim)
            })
        })
    }
}

/// Extract inner `(...)` of `[distinct ]!Head(...)` when `)` closes the whole string.
pub(crate) fn di_outer<'a>(rhs: &'a str, req_distinct: bool, heads: &[&str]) -> Option<&'a str> {
    let mut c = Sc::new(rhs);
    let has_distinct = c.word_is("distinct");
    if req_distinct && !has_distinct {
        return None;
    }
    let head = c.bang_ident()?;
    let full = format!("!{head}");
    if !heads.contains(&full.as_str()) || !c.ch(b'(') {
        return None;
    }
    let start = c.i;
    let (mut q, mut d) = (false, 1i32);
    for (off, b) in rhs[start..].bytes().enumerate() {
        if b == b'"' {
            q = !q;
        } else if !q {
            if b == b'(' {
                d += 1;
            } else if b == b')' {
                d -= 1;
                if d == 0 {
                    let inner = rhs[start..start + off].trim();
                    let rest = rhs[start + off + 1..].trim();
                    return (!inner.is_empty() && rest.is_empty()).then_some(inner);
                }
            }
        }
    }
    None
}

pub(crate) fn di_fields(inner: &str) -> Option<Vec<(&str, &str)>> {
    let mut items = Vec::new();
    let (mut start, mut q, mut d) = (0usize, false, 0i32);
    for (i, b) in inner.bytes().enumerate() {
        if b == b'"' {
            q = !q;
        } else if !q {
            match b {
                b'(' => d += 1,
                b')' => d -= 1,
                b',' if d == 0 => {
                    items.push(&inner[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    items.push(&inner[start..]);
    let mut out = Vec::with_capacity(items.len());
    for raw in items {
        let mut c = Sc::new(raw);
        let key = c.field_key()?;
        c.ws();
        let val = raw[c.i..].trim();
        if val.is_empty() {
            return None;
        }
        out.push((key, val));
    }
    Some(out)
}

pub(crate) fn di_basic_type(rhs: &str, allow_distinct: bool) -> bool {
    let Some(inner) = di_outer(rhs, false, &["!DIBasicType"]) else {
        return false;
    };
    if !allow_distinct && Sc::new(rhs).word_is("distinct") {
        return false;
    }
    let Some(fields) = di_fields(inner) else {
        return false;
    };
    let schema = ["name", "size", "encoding"];
    let (mut prev, mut req) = (None, 0u8);
    for (k, v) in fields {
        let Some(pos) = schema.iter().position(|s| *s == k) else {
            return false;
        };
        if prev.is_some_and(|p| pos <= p) {
            return false;
        }
        prev = Some(pos);
        let mut vc = Sc::new(v);
        let ok = match k {
            "name" => {
                req |= 1;
                vc.quoted() && vc.done()
            }
            "size" => vc.uint_max(u64::MAX) && vc.done(),
            "encoding" => {
                req |= 2;
                vc.word().is_some_and(|w| ENCODINGS.contains(&w)) && vc.done()
            }
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    req == 0b11
}

pub(crate) fn di_local_var(rhs: &str, metas: &HashMap<&str, &str>) -> bool {
    let Some(inner) = di_outer(rhs, false, &["!DILocalVariable"]) else {
        return false;
    };
    let Some(fields) = di_fields(inner) else {
        return false;
    };
    let schema = ["name", "arg", "scope", "file", "line", "type", "align"];
    let (mut prev, mut req) = (None, 0u8);
    for (k, v) in fields {
        let Some(pos) = schema.iter().position(|s| *s == k) else {
            return false;
        };
        if prev.is_some_and(|p| pos <= p) {
            return false;
        }
        prev = Some(pos);
        let mut vc = Sc::new(v);
        let ok = match k {
            "name" => vc.quoted() && vc.done(),
            "arg" => vc.uint_max(u64::from(u16::MAX)) && vc.done(),
            "scope" => {
                req |= 1;
                vc.meta_num()
                    .filter(|_| vc.done())
                    .and_then(|m| metas.get(m))
                    .is_some_and(|r| di_outer(r, false, &SCOPE_HEADS).is_some())
            }
            "file" => {
                req |= 2;
                vc.meta_num()
                    .filter(|_| vc.done())
                    .and_then(|m| metas.get(m))
                    .is_some_and(|r| di_outer(r, false, &["!DIFile"]).is_some())
            }
            "line" => {
                req |= 4;
                vc.uint_max(u64::from(u32::MAX)) && vc.done()
            }
            "type" => {
                req |= 8;
                if let Some(m) = vc.meta_num() {
                    vc.done()
                        && metas.get(m).is_some_and(|r| {
                            di_basic_type(r, true) || di_outer(r, false, &TYPE_HEADS).is_some()
                        })
                } else {
                    di_basic_type(v, false)
                }
            }
            "align" => vc.uint_max(u64::from(u32::MAX)) && vc.done(),
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    req == 0b1111
}

pub(crate) fn di_location<'a>(
    start_id: &'a str,
    metas: &HashMap<&'a str, &'a str>,
    ok_locs: &mut HashSet<&'a str>,
) -> bool {
    if ok_locs.contains(start_id) {
        return true;
    }
    let mut seen = HashSet::new();
    let mut cur = start_id;
    loop {
        if ok_locs.contains(cur) {
            ok_locs.extend(seen);
            return true;
        }
        if !seen.insert(cur) {
            return false;
        }
        let Some(rhs) = metas.get(cur) else {
            return false;
        };
        let Some(inner) = di_outer(rhs, false, &["!DILocation"]) else {
            return false;
        };
        let Some(fields) = di_fields(inner) else {
            return false;
        };
        let schema = ["line", "column", "scope", "inlinedAt"];
        let (mut prev, mut req, mut next_loc) = (None, 0u8, None);
        for (k, v) in fields {
            let Some(pos) = schema.iter().position(|s| *s == k) else {
                return false;
            };
            if prev.is_some_and(|p| pos <= p) {
                return false;
            }
            prev = Some(pos);
            let mut vc = Sc::new(v);
            let ok = match k {
                "line" => {
                    req |= 1;
                    vc.uint_max(u64::from(u32::MAX)) && vc.done()
                }
                "column" => vc.uint_max(u64::from(u16::MAX)) && vc.done(),
                "scope" => {
                    req |= 2;
                    vc.meta_num()
                        .filter(|_| vc.done())
                        .and_then(|m| metas.get(m))
                        .is_some_and(|r| di_outer(r, false, &SCOPE_HEADS).is_some())
                }
                "inlinedAt" => {
                    next_loc = vc.meta_num().filter(|_| vc.done());
                    next_loc.is_some()
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        if req != 0b11 {
            return false;
        }
        match next_loc {
            Some(n) => cur = n,
            None => {
                ok_locs.extend(seen);
                return true;
            }
        }
    }
}
