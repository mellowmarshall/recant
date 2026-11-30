//! The checker's reading of a local array's words across blocks (#1017),
//! written apart from the lifter's (`recant_lift::local_region`). Trusted
//! code: it decides which value a load of a local array reads when the
//! load's block did not set it, as LLVM's memory does.
//!
//! **The rule.** A block starts with each word of each array as the end
//! of each predecessor left it (the labels its `br` names). A read in
//! block `B` of bytes `B` has neither set nor unset (a store, a fill, a
//! copy, a lifetime marker) reads their value on entry to `B`, named
//! `%loc.<array>.<byte>.<type>.<B>`: at `B`'s top (after its own phis) a
//! `phi` of that type with, from each predecessor `P` in text order, the
//! value the bytes hold at `P`'s end: the word `P` last set there of that
//! width (for an `i64` read, also 0 when a fill set both 32-bit words), or
//! when `P` neither set nor unset them, their value on entry to `P`, by
//! the same rule. A path to the entry block, to a lifetime marker or to a
//! word of another width refuses the read as before: no claim reads
//! `undef`.
//!
//! Each value is named once per block, bytes and type, made when first
//! read (Braun et al., 2013). A `phi` whose incoming values, other than
//! itself, are one value is that value; this is repeated until none is,
//! so a block that only passes a word on writes no line. Why it is sound:
//! every run reaches `B` from one predecessor, whose end holds exactly the
//! value that predecessor's entry gives the `phi`; a value all paths agree
//! on is that value on each.

use crate::llvm_alloca::{No, State};
use std::collections::{BTreeMap, HashMap};

/// A read's width: an `i32` word, an `i64` word, an `i8` cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Width {
    W32,
    W64,
    W8,
}

impl Width {
    fn ty(self) -> &'static str {
        match self {
            Width::W32 => "i32",
            Width::W64 => "i64",
            Width::W8 => "i8",
        }
    }

    fn size(self) -> u32 {
        match self {
            Width::W32 => 4,
            Width::W64 => 8,
            Width::W8 => 1,
        }
    }
}

/// An array at the end of a block.
#[derive(Clone)]
struct End {
    set: BTreeMap<u32, String>,
    wide: BTreeMap<u32, String>,
    cells: BTreeMap<u32, String>,
    open: bool,
    hit: Vec<(u32, u32)>,
}

/// A block as read: label, label line, `br` targets, each array at its end.
struct Block {
    label: String,
    line: usize,
    to: Vec<String>,
    ends: Vec<End>,
}

/// A value read on entry to a block.
struct Phi {
    name: String,
    block: String,
    arr: usize,
    at: u32,
    width: Width,
    why: String,
    from: Vec<(String, String)>,
}

/// The blocks read so far and the values read on entry to them.
#[derive(Default)]
pub(crate) struct Region {
    blocks: Vec<Block>,
    current: Option<(String, usize)>,
    to: Vec<String>,
    phis: Vec<Phi>,
    index: HashMap<(String, usize, u32, Width), usize>,
    same: HashMap<String, String>,
    /// The run-time stores into byte cells read so far
    /// (`crate::llvm_alloca_cells`).
    pub(crate) cell_stores: usize,
}

/// Whether bytes `[at, at + n)` meet a range of `hit`.
fn meets(hit: &[(u32, u32)], at: u32, n: u32) -> bool {
    hit.iter()
        .any(|&(o, len)| u64::from(o) < u64::from(at) + u64::from(n) && at < o + len)
}

impl Region {
    /// The targets of `br` operands `tail` in the current block.
    pub(crate) fn br(&mut self, tail: &str) {
        if self.current.is_none() {
            return;
        }
        for piece in tail.split("label %").skip(1) {
            let end = piece.find([',', ' ']).unwrap_or(piece.len());
            self.to.push(piece[..end].trim_matches('"').to_string());
        }
    }

    /// `v` read through every `phi` found to be another value.
    fn value(&self, v: &str) -> String {
        let mut v = v.to_string();
        loop {
            match v.strip_prefix('%').and_then(|n| self.same.get(n)) {
                Some(w) => v = w.clone(),
                None => return v,
            }
        }
    }
}

impl State {
    /// The current block's end (if one is open).
    fn end_block(&mut self) {
        let Some((label, line)) = self.region.current.take() else {
            return;
        };
        let ends = self
            .arrs
            .iter()
            .map(|a| End {
                set: a.set.clone(),
                wide: a.wide.clone(),
                cells: a.cells.clone(),
                open: a.open,
                hit: a.hit.clone(),
            })
            .collect();
        let to = std::mem::take(&mut self.region.to);
        self.region.blocks.push(Block {
            label,
            line,
            to,
            ends,
        });
    }

    /// Block `label` on line `n` begins: each array as on entry.
    pub(crate) fn begin_block(&mut self, label: &str, n: usize) {
        self.end_block();
        self.region.current = Some((label.to_string(), n));
        for a in &mut self.arrs {
            a.set.clear();
            a.wide.clear();
            a.cells.clear();
            a.hit.clear();
            a.open = true;
        }
    }

    /// The function's end: the last block ends, each value read on entry
    /// to a block gets its incoming values.
    pub(crate) fn end_region(&mut self) -> Result<(), No> {
        self.end_block();
        if self.region.phis.is_empty() {
            return Ok(());
        }
        self.settle()
    }

    /// The value bytes `at..` of array `a` (of `width`) hold on entry to
    /// the current block, or `why` when they hold none.
    pub(crate) fn on_entry(
        &mut self,
        a: usize,
        at: u32,
        width: Width,
        why: String,
    ) -> Result<String, No> {
        let arr = &self.arrs[a];
        if !arr.open || meets(&arr.hit, at, width.size()) {
            return Err(No(Some(a), why));
        }
        let Some((block, _)) = self.region.current.clone() else {
            return Err(No(Some(a), why));
        };
        self.phi_of(&block, a, at, width, why)
    }

    fn phi_of(
        &mut self,
        block: &str,
        a: usize,
        at: u32,
        width: Width,
        why: String,
    ) -> Result<String, No> {
        let key = (block.to_string(), a, at, width);
        if let Some(&k) = self.region.index.get(&key) {
            return Ok(format!("%{}", self.region.phis[k].name));
        }
        let name = format!("loc.{}.{at}.{}.{block}", self.arrs[a].name, width.ty());
        let ok = !name.is_empty()
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-');
        if !ok || self.defs.contains(&name) {
            return Err(No(Some(a), format!("a value `%{name}` it cannot name")));
        }
        self.region.index.insert(key, self.region.phis.len());
        self.region.phis.push(Phi {
            name: name.clone(),
            block: block.to_string(),
            arr: a,
            at,
            width,
            why,
            from: Vec::new(),
        });
        Ok(format!("%{name}"))
    }

    /// The value phi `k`'s bytes hold at the end of block `b`.
    fn at_end(&mut self, b: usize, k: usize) -> Result<String, No> {
        let (a, at, width, why) = {
            let p = &self.region.phis[k];
            (p.arr, p.at, p.width, p.why.clone())
        };
        let Some(end) = self.region.blocks[b].ends.get(a) else {
            return Err(No(Some(a), why));
        };
        let got = match width {
            Width::W32 => end.set.get(&at).cloned(),
            Width::W8 => end.cells.get(&at).cloned(),
            Width::W64 => match end.wide.get(&at) {
                Some(v) => Some(v.clone()),
                None => {
                    let zero = |w: u32| end.set.get(&w).map(String::as_str) == Some("0");
                    (zero(at) && zero(at + 4)).then(|| "0".to_string())
                }
            },
        };
        if let Some(v) = got {
            return Ok(v);
        }
        if !end.open || meets(&end.hit, at, width.size()) {
            return Err(No(Some(a), why));
        }
        let label = self.region.blocks[b].label.clone();
        self.phi_of(&label, a, at, width, why)
    }

    /// Each value read on entry given its incoming values, then each one
    /// of a single incoming value (but itself) replaced by that value.
    fn settle(&mut self) -> Result<(), No> {
        let mut k = 0;
        while k < self.region.phis.len() {
            let block = self.region.phis[k].block.clone();
            let preds: Vec<usize> = (0..self.region.blocks.len())
                .filter(|&b| self.region.blocks[b].to.contains(&block))
                .collect();
            if preds.is_empty() {
                let p = &self.region.phis[k];
                return Err(No(Some(p.arr), p.why.clone()));
            }
            for b in preds {
                let v = self.at_end(b, k)?;
                let label = self.region.blocks[b].label.clone();
                self.region.phis[k].from.push((v, label));
            }
            k += 1;
        }
        let mut again = true;
        while again {
            again = false;
            for p in &self.region.phis {
                if self.region.same.contains_key(&p.name) {
                    continue;
                }
                let me = format!("%{}", p.name);
                let mut seen: Option<String> = None;
                let mut one = true;
                for (v, _) in &p.from {
                    let v = self.region.value(v);
                    if v == me {
                        continue;
                    }
                    match &seen {
                        None => seen = Some(v),
                        Some(s) if *s == v => {}
                        Some(_) => one = false,
                    }
                }
                let Some(v) = seen else {
                    return Err(No(Some(p.arr), p.why.clone()));
                };
                if one {
                    self.region.same.insert(p.name.clone(), v);
                    again = true;
                    break;
                }
            }
        }
        Ok(())
    }

    /// The rewritten lines: each value read on entry that is no other
    /// value as a `phi` at its block's top, each forwarded load and each
    /// such value read as what it is.
    pub(crate) fn region_out(&self) -> Vec<(usize, String)> {
        let r = &self.region;
        if r.phis.is_empty() {
            return self.forwarded();
        }
        let mut out = self.out.clone();
        for p in &r.phis {
            if r.same.contains_key(&p.name) {
                continue;
            }
            let Some(line) = r.blocks.iter().find(|b| b.label == p.block).map(|b| b.line) else {
                continue;
            };
            let Some(top) = out
                .iter()
                .position(|(n, l)| *n == line && !l.starts_with(char::is_whitespace))
            else {
                continue;
            };
            let mut at = top + 1;
            while at < out.len() && out[at].1.contains(" = phi ") {
                at += 1;
            }
            let from: Vec<String> = p
                .from
                .iter()
                .map(|(v, b)| format!("[ {}, %{b} ]", r.value(v)))
                .collect();
            let text = format!("  %{} = phi {} {}", p.name, p.width.ty(), from.join(", "));
            out.insert(at, (line, text));
        }
        let mut map: BTreeMap<String, String> = self
            .forward
            .iter()
            .map(|(k, v)| (k.clone(), r.value(v)))
            .collect();
        for k in r.same.keys() {
            map.insert(k.clone(), r.value(&format!("%{k}")));
        }
        out.iter()
            .map(|(n, l)| (*n, crate::llvm_mem_reload::renamed(l, &map)))
            .collect()
    }
}
