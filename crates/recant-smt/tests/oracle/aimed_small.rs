//! Module indexing, small-module slicing, and zero-allocation streaming
//! scrubbing hash for #577's kept aimed-edit oracle (`oracle/aimed.rs`).

use super::super::{grammar_ir, harness};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Digest(usize, u64, u64);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadHash {
    Panic,
    Refused,
    Ok(Digest),
}

impl ReadHash {
    pub(super) fn is_ok(self) -> bool {
        matches!(self, Self::Ok(_))
    }
    pub(super) fn is_panic(self) -> bool {
        matches!(self, Self::Panic)
    }
}

struct Hasher {
    len: usize,
    h1: u64,
    h2: u64,
}

impl Hasher {
    fn new() -> Self {
        Self {
            len: 0,
            h1: 0xcbf29ce484222325,
            h2: 0x9e3779b97f4a7c15,
        }
    }
    fn push(&mut self, bytes: &[u8]) {
        self.len += bytes.len();
        for &b in bytes {
            self.h1 = (self.h1 ^ b as u64).wrapping_mul(0x100000001b3);
            self.h2 = (self.h2 ^ b as u64)
                .wrapping_mul(0x9e3779b97f4a7c15)
                .rotate_left(13);
        }
    }
    fn finish(self) -> Digest {
        Digest(self.len, self.h1, self.h2)
    }
}

pub(super) fn hash_opt(s: Option<String>) -> Option<Digest> {
    s.as_deref().map(|t| {
        let mut h = Hasher::new();
        h.push(t.as_bytes());
        h.finish()
    })
}

struct ScrubHash {
    h: Hasher,
    buf: String,
    mode: u8,
}

impl ScrubHash {
    fn new() -> Self {
        Self {
            h: Hasher::new(),
            buf: String::new(),
            mode: 0,
        }
    }
    fn pump(&mut self) {
        loop {
            match self.mode {
                1 => {
                    if let Some(i) = self.buf.find(" }") {
                        self.buf.drain(..i + 2);
                        self.h.push(b"Span");
                        self.mode = 0;
                    } else {
                        let space = self.buf.ends_with(' ');
                        self.buf.clear();
                        if space {
                            self.buf.push(' ');
                        }
                        break;
                    }
                }
                2 => {
                    let digits = self.buf.bytes().take_while(u8::is_ascii_digit).count();
                    self.buf.drain(..digits);
                    if self.buf.is_empty() {
                        break;
                    }
                    self.mode = 0;
                }
                _ => {
                    let Some(at) = self.buf.find(['S', 'm']) else {
                        self.h.push(self.buf.as_bytes());
                        self.buf.clear();
                        break;
                    };
                    if at > 0 {
                        self.h.push(&self.buf.as_bytes()[..at]);
                        self.buf.drain(..at);
                    }
                    if self.buf.starts_with("Span { start: ") {
                        self.buf.drain(..14);
                        self.mode = 1;
                    } else if "Span { start: ".starts_with(&self.buf) {
                        break;
                    } else if self.buf.starts_with("memcpy.") || self.buf.starts_with("memcpy_") {
                        self.buf.drain(..7);
                        self.h.push(b"memcpy.#");
                        self.mode = 2;
                    } else if "memcpy.".starts_with(&self.buf) || "memcpy_".starts_with(&self.buf) {
                        break;
                    } else {
                        self.h.push(&self.buf.as_bytes()[..1]);
                        self.buf.drain(..1);
                    }
                }
            }
        }
    }
    fn finish(mut self) -> Digest {
        if self.mode == 0 {
            self.h.push(self.buf.as_bytes());
        } else if self.mode == 1 {
            self.h.push(b"Span");
        }
        self.h.finish()
    }
}

impl std::fmt::Write for ScrubHash {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.buf.push_str(s);
        self.pump();
        Ok(())
    }
}

pub(super) fn read_hashed(text: &str, sym: &str, caps: &[(&str, u32)]) -> (ReadHash, ReadHash) {
    use std::fmt::Write;
    fn cvt<E>(r: std::thread::Result<Result<Digest, E>>) -> ReadHash {
        match r {
            Err(_) => ReadHash::Panic,
            Ok(Err(_)) => ReadHash::Refused,
            Ok(Ok(d)) => ReadHash::Ok(d),
        }
    }
    let lift = harness::catch_quiet(|| {
        recant_lift::lift_with(text, sym, caps).map(|l| {
            let mut h = ScrubHash::new();
            let _ = write!(
                h,
                "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
                l.program, l.module, l.memory, l.inputs, l.outputs, l.panics
            );
            h.finish()
        })
    });
    let check = harness::catch_quiet(|| {
        recant_smt::llvm_ir::read_with(text, sym, caps).map(|f| {
            let mut h = ScrubHash::new();
            let _ = write!(h, "{f:?}");
            h.finish()
        })
    });
    (cvt(lift), cvt(check))
}

pub(super) struct ModIndex<'a> {
    pub lines: Vec<&'a str>,
    pub datalayout: Vec<usize>,
    pub by_at: BTreeMap<String, Vec<usize>>,
    pub by_group: BTreeMap<String, Vec<usize>>,
    pub by_meta: BTreeMap<String, usize>,
    pub meta_children: BTreeMap<usize, Vec<usize>>,
}

pub(super) fn index_module(ir: &str) -> ModIndex<'_> {
    let lines: Vec<&str> = ir.lines().collect();
    let mut datalayout = Vec::new();
    let mut by_at: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut by_group: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut by_meta: BTreeMap<String, usize> = BTreeMap::new();
    for (k, &l) in lines.iter().enumerate() {
        if l.starts_with("target datalayout") {
            datalayout.push(k);
        } else if let Some(rest) = l.strip_prefix('@') {
            if let Some(n) = rest.split(" = ").next().filter(|_| l.contains(" = ")) {
                by_at.entry(n.to_string()).or_default().push(k);
            }
        } else if l.starts_with("declare ") {
            if let Some(at) = l.find('@')
                && let Some(end) = l[at + 1..].find('(')
            {
                by_at
                    .entry(l[at + 1..at + 1 + end].to_string())
                    .or_default()
                    .push(k);
            }
        } else if let Some(rest) = l.strip_prefix("attributes ") {
            if let Some(g) = rest.split(' ').next().filter(|g| g.starts_with('#')) {
                by_group.entry(g.to_string()).or_default().push(k);
            }
        } else if l.starts_with('!')
            && let Some((h, rhs)) = meta_code(l).split_once('=')
            && let Some(n) = h.trim_end().strip_prefix('!')
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            by_meta.insert(n.to_string(), k);
            let _ = rhs;
        }
    }
    let meta_children: BTreeMap<usize, Vec<usize>> = by_meta
        .values()
        .map(|&mk| {
            let refs = meta_refs(meta_code(lines[mk]))
                .into_iter()
                .filter_map(|r| by_meta.get(r).copied())
                .collect();
            (mk, refs)
        })
        .collect();
    ModIndex {
        lines,
        datalayout,
        by_at,
        by_group,
        by_meta,
        meta_children,
    }
}

/// The body lines of `span` and of every function of the module it calls,
/// transitively (#766: both readers inline a call of a function of the
/// module, so its lines are the caller's meaning).
fn with_callees(idx: &ModIndex<'_>, span: (usize, usize)) -> Vec<usize> {
    let mut spans = vec![span];
    let mut k = 0;
    while k < spans.len() {
        let (a, b) = spans[k];
        k += 1;
        let calls = (a + 1..=b).filter(|&j| idx.lines[j].starts_with("  call void @"));
        for j in calls.collect::<Vec<_>>() {
            let l = idx.lines[j];
            let head = &l[l.find('@').unwrap_or(0)..=l.find('(').unwrap_or(0)];
            let def = idx
                .lines
                .iter()
                .position(|d| d.starts_with("define ") && d.contains(head));
            if let Some(d) = def.filter(|d| !spans.iter().any(|s| s.0 == *d)) {
                let end = d + idx.lines[d..]
                    .iter()
                    .position(|x| x.starts_with('}'))
                    .unwrap_or(0);
                spans.push((d, end));
            }
        }
    }
    spans.into_iter().flat_map(|(a, b)| a..=b).collect()
}

pub(super) fn small_from(
    idx: &ModIndex<'_>,
    span: (usize, usize),
    edit: Option<(usize, &str, bool)>,
    with_meta: bool,
) -> String {
    let line_at = |k: usize| -> &str {
        match edit {
            Some((ek, et, _)) if k == ek => et,
            Some((ek, _, true)) if k == ek + 1 => "",
            _ => idx.lines[k],
        }
    };
    let body = with_callees(idx, span);
    let mut header_idx: Vec<usize> = idx.datalayout.clone();
    let named: BTreeSet<String> = body
        .iter()
        .flat_map(|&k| grammar_ir::tokens(line_at(k)))
        .filter_map(|t| t.strip_prefix('@').map(str::to_string))
        .collect();
    for n in &named {
        if let Some(ks) = idx.by_at.get(n) {
            for &k in ks {
                let l = line_at(k);
                header_idx.push(k);
                if l.starts_with('@') {
                    for f in grammar_ir::tokens(l)
                        .into_iter()
                        .skip(1)
                        .filter_map(|t| t.strip_prefix('@').map(str::to_string))
                    {
                        if let Some(fs) = idx.by_at.get(&f) {
                            header_idx.extend(fs.iter().copied());
                        }
                    }
                } else if l.starts_with("declare ") {
                    for g in l.rsplit(')').next().unwrap_or_default().split(' ') {
                        if g.starts_with('#')
                            && let Some(gs) = idx.by_group.get(g)
                        {
                            header_idx.extend(gs.iter().copied());
                        }
                    }
                }
            }
        }
    }
    for &k in &body {
        for t in grammar_ir::tokens(line_at(k)) {
            if t.len() > 1
                && t.starts_with('#')
                && t[1..].bytes().all(|b| b.is_ascii_digit())
                && let Some(gs) = idx.by_group.get(&t)
            {
                header_idx.extend(gs.iter().copied());
            }
        }
    }
    let _ = with_meta;
    let mut seen: HashSet<&str> = HashSet::new();
    let mut kept_headers: Vec<&str> = Vec::new();
    let mut out = String::new();
    for k in header_idx {
        let l = line_at(k);
        if seen.insert(l) {
            kept_headers.push(l);
            out.push_str(l);
            out.push('\n');
        }
    }
    out.push('\n');
    for &k in &body {
        out.push_str(line_at(k));
        out.push('\n');
    }
    let edited_line = edit.map(|(ek, _, _)| ek);
    let mut work: Vec<usize> = kept_headers
        .iter()
        .copied()
        .chain(body.iter().map(|&k| line_at(k)))
        .flat_map(|l| meta_refs(meta_code(l)))
        .filter_map(|r| idx.by_meta.get(r).copied())
        .collect();
    let mut meta_idx: BTreeSet<usize> = BTreeSet::new();
    while let Some(mk) = work.pop() {
        if meta_idx.insert(mk) {
            if edited_line == Some(mk) {
                work.extend(
                    meta_refs(meta_code(line_at(mk)))
                        .into_iter()
                        .filter_map(|r| idx.by_meta.get(r).copied()),
                );
            } else if let Some(ch) = idx.meta_children.get(&mk) {
                work.extend(ch.iter().copied());
            }
        }
    }
    for mk in meta_idx {
        out.push_str(line_at(mk));
        out.push('\n');
    }
    out
}

fn meta_code(raw: &str) -> &str {
    let mut q = false;
    for (i, b) in raw.bytes().enumerate() {
        if b == b'"' {
            q = !q;
        } else if !q && b == b';' {
            return &raw[..i];
        }
    }
    raw
}

fn meta_refs(code: &str) -> Vec<&str> {
    let b = code.as_bytes();
    let (mut out, mut q, mut i) = (Vec::new(), false, 0usize);
    while i < b.len() {
        if b[i] == b'"' {
            q = !q;
            i += 1;
        } else if !q && b[i] == b'!' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            let n = b[i + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
            let after = b.get(i + 1 + n).copied();
            if !after.is_some_and(|x| x.is_ascii_alphanumeric() || b"-$._\"".contains(&x)) {
                out.push(&code[i + 1..i + 1 + n]);
            }
            i += 1 + n;
        } else {
            i += 1;
        }
    }
    out
}
