//! A local array's words read across blocks (#1017): `poly1305::mac`
//! keeps its accumulator `%h` (five `i64`) in a local array across its
//! block loop, reads its key's limbs `%r` in the loop body that the entry
//! block set, and its 17 byte cells `%b` (`crate::local_cells`) through
//! the inner loop that stores them.
//!
//! **The rule.** Each block starts with every word of every local array
//! as it was at the end of each predecessor (#766 unset them at every
//! label instead). A read in block `B` of bytes that `B` has neither set
//! nor unset (a store, a fill, a copy into them, a lifetime marker) reads
//! the value they hold on entry to `B`: the value `%loc.<array>.<byte>.<
//! type>.<B>`, a `phi` of that type at the top of `B` (after its own
//! phis) whose value from each predecessor `P` (in text order) is the
//! value the same bytes hold at the end of `P`: the word `P` last set
//! there of the same width (a fill's 0 for an `i64` read of two filled
//! words), or, when `P` has neither set nor unset them, the value they
//! hold on entry to `P`, by the same rule. A read that reaches the entry
//! block, a lifetime marker or a word of another width on any path is
//! refused by name, as before: no claim reads `undef`.
//!
//! The values are made on demand and named once per block, bytes and type
//! (the construction of Braun et al., "Simple and Efficient Construction
//! of Static Single Assignment Form", 2013): a `phi` whose values are all
//! one value (or itself) is that value, again until none is, so a block
//! that only passes a word on makes no line. A `phi` value left is a line
//! of the text the reader then reads, beside the function's own. The
//! successors of a block are the labels its `br` names; a block that ends
//! otherwise has none.
//!
//! recant-smt reads the same rule apart (`llvm_alloca_region`).

use crate::local::{Fail, Pass};
use std::collections::HashMap;

/// The width of a read of a local array's bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    /// A 32-bit word.
    Word,
    /// A 64-bit word (#998).
    Wide,
    /// A 16-bit half-word (`crate::local_array`).
    Half,
    /// A byte cell (`crate::local_cells`).
    Cell,
}

impl Kind {
    fn ty(self) -> &'static str {
        match self {
            Kind::Word => "i32",
            Kind::Wide => "i64",
            Kind::Half => "i16",
            Kind::Cell => "i8",
        }
    }

    fn bytes(self) -> u32 {
        match self {
            Kind::Word => 4,
            Kind::Wide => 8,
            Kind::Half => 2,
            Kind::Cell => 1,
        }
    }
}

/// One local array at the end of a block.
#[derive(Clone)]
struct Exit {
    words: HashMap<u32, String>,
    wide: HashMap<u32, String>,
    halves: HashMap<u32, String>,
    cells: HashMap<u32, String>,
    inherit: bool,
    touched: Vec<(u32, u32)>,
}

/// A block of the scan: its label, its label's line, the labels its `br`
/// names, and each local array at its end.
struct Seen {
    label: String,
    line: usize,
    succs: Vec<String>,
    exits: Vec<Exit>,
}

/// A value read on entry to a block: its name, the block, the local and
/// bytes, the width, the refusal when no value reaches it, and its value
/// from each predecessor.
struct Entry {
    name: String,
    block: String,
    local: usize,
    off: u32,
    kind: Kind,
    why: String,
    incoming: Vec<(String, String)>,
}

/// The blocks met so far and the values read on entry to them.
#[derive(Default)]
pub(crate) struct Region {
    seen: Vec<Seen>,
    open: Option<(String, usize)>,
    succs: Vec<String>,
    entries: Vec<Entry>,
    named: HashMap<(String, usize, u32, Kind), usize>,
    alias: HashMap<String, String>,
    /// The run-time stores into byte cells so far (`crate::local_cells`).
    pub(crate) stores: usize,
}

impl Region {
    /// The labels of the `br` operands `rest` of the open block.
    pub(crate) fn branch(&mut self, rest: &str) {
        if self.open.is_none() {
            // a block with no label: no read reaches through it
            return;
        }
        let mut t = rest;
        while let Some(at) = t.find("label %") {
            t = &t[at + 7..];
            let end = t.find([',', ' ']).unwrap_or(t.len());
            self.succs.push(t[..end].trim_matches('"').to_string());
        }
    }

    /// `v` with every value found to be another value replaced by it.
    fn resolve(&self, v: &str) -> String {
        let mut v = v.to_string();
        while let Some(to) = v.strip_prefix('%').and_then(|n| self.alias.get(n)) {
            v = to.clone();
        }
        v
    }
}

/// Whether `n` is a name the pass may write unquoted.
fn plain(n: &str) -> bool {
    !n.is_empty()
        && n.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

/// Whether `(off, len)` overlaps a range of `touched`.
fn overlaps(touched: &[(u32, u32)], off: u32, len: u32) -> bool {
    touched.iter().any(|&(o, n)| o < off + len && off < o + n)
}

impl Pass {
    /// The end of the function: the last block ends, and each value read
    /// on entry to a block is given its values.
    pub(crate) fn close_region(&mut self) -> Result<(), Fail> {
        self.snapshot();
        match self.region.entries.is_empty() {
            true => Ok(()),
            false => self.resolve_entries(),
        }
    }

    /// The end of the open block (if any): each local array as it is.
    fn snapshot(&mut self) {
        if let Some((label, line)) = self.region.open.take() {
            let exits = self
                .locals
                .iter()
                .map(|l| Exit {
                    words: l.words.clone(),
                    wide: l.wide.clone(),
                    halves: l.halves.clone(),
                    cells: l.cells.clone(),
                    inherit: l.inherit,
                    touched: l.touched.clone(),
                })
                .collect();
            let succs = std::mem::take(&mut self.region.succs);
            self.region.seen.push(Seen {
                label,
                line,
                succs,
                exits,
            });
        }
    }

    /// Block `label` (on line `n`) opens: every word as at its entry.
    pub(crate) fn enter_block(&mut self, label: &str, n: usize) {
        self.snapshot();
        self.region.open = Some((label.to_string(), n));
        for l in &mut self.locals {
            l.words.clear();
            l.wide.clear();
            l.halves.clear();
            l.cells.clear();
            l.touched.clear();
            l.inherit = true;
        }
    }

    /// The value bytes `off..` of local `l` of width `kind` hold on entry
    /// to the open block; `why` when they hold none there.
    pub(crate) fn inherited(
        &mut self,
        l: usize,
        off: u32,
        kind: Kind,
        why: String,
    ) -> Result<String, Fail> {
        let local = &self.locals[l];
        let block = self.region.open.as_ref().map(|b| b.0.clone());
        match block {
            Some(b) if local.inherit && !overlaps(&local.touched, off, kind.bytes()) => {
                self.entry_value(&b, l, off, kind, why)
            }
            _ => Err((Some(l), why)),
        }
    }

    /// The name of the value bytes `off..` of `l` hold on entry to `block`.
    fn entry_value(
        &mut self,
        block: &str,
        l: usize,
        off: u32,
        kind: Kind,
        why: String,
    ) -> Result<String, Fail> {
        let key = (block.to_string(), l, off, kind);
        if let Some(&e) = self.region.named.get(&key) {
            return Ok(format!("%{}", self.region.entries[e].name));
        }
        let name = format!("loc.{}.{off}.{}.{block}", self.locals[l].name, kind.ty());
        if !plain(&name) || self.defined.contains(&name) {
            return Err((Some(l), format!("a value `%{name}` it cannot name")));
        }
        self.region.named.insert(key, self.region.entries.len());
        self.region.entries.push(Entry {
            name: name.clone(),
            block: block.to_string(),
            local: l,
            off,
            kind,
            why,
            incoming: Vec::new(),
        });
        Ok(format!("%{name}"))
    }

    /// The value bytes `off..` of `l` hold at the end of seen block `p`.
    fn exit_value(&mut self, p: usize, e: usize) -> Result<String, Fail> {
        let (l, off, kind) = {
            let x = &self.region.entries[e];
            (x.local, x.off, x.kind)
        };
        let fail = || Err((Some(l), self.region.entries[e].why.clone()));
        let Some(x) = self.region.seen[p].exits.get(l) else {
            return fail();
        };
        let set = match kind {
            Kind::Word => x.words.get(&off).cloned(),
            Kind::Half => x.halves.get(&off).cloned(),
            Kind::Cell => x.cells.get(&off).cloned(),
            Kind::Wide => x.wide.get(&off).cloned().or_else(|| {
                let zero = |w: u32| x.words.get(&w).is_some_and(|v| v == "0");
                (zero(off) && zero(off + 4)).then(|| "0".to_string())
            }),
        };
        if let Some(v) = set {
            return Ok(v);
        }
        if !x.inherit || overlaps(&x.touched, off, kind.bytes()) {
            return fail();
        }
        let (label, why) = (
            self.region.seen[p].label.clone(),
            self.region.entries[e].why.clone(),
        );
        self.entry_value(&label, l, off, kind, why)
    }

    /// Each value read on entry to a block given its values from the
    /// predecessors, then each one of a single value replaced by it.
    fn resolve_entries(&mut self) -> Result<(), Fail> {
        let mut e = 0;
        while e < self.region.entries.len() {
            let block = self.region.entries[e].block.clone();
            let preds: Vec<usize> = (0..self.region.seen.len())
                .filter(|&p| self.region.seen[p].succs.contains(&block))
                .collect();
            if preds.is_empty() {
                let x = &self.region.entries[e];
                return Err((Some(x.local), x.why.clone()));
            }
            for p in preds {
                let v = self.exit_value(p, e)?;
                let from = self.region.seen[p].label.clone();
                self.region.entries[e].incoming.push((v, from));
            }
            e += 1;
        }
        loop {
            let mut changed = false;
            for e in 0..self.region.entries.len() {
                let x = &self.region.entries[e];
                if self.region.alias.contains_key(&x.name) {
                    continue;
                }
                let me = format!("%{}", x.name);
                let vals: Vec<String> = x
                    .incoming
                    .iter()
                    .map(|(v, _)| self.region.resolve(v))
                    .filter(|v| *v != me)
                    .collect();
                let Some(v) = vals.first() else {
                    return Err((Some(x.local), x.why.clone()));
                };
                if vals.iter().all(|w| w == v) {
                    let (n, v) = (x.name.clone(), v.clone());
                    self.region.alias.insert(n, v);
                    changed = true;
                }
            }
            if !changed {
                return Ok(());
            }
        }
    }

    /// The pass's lines: each value read on entry to a block that is no
    /// other value as a `phi` at the block's top, then every forwarded
    /// load and every such value read as what it is.
    pub(crate) fn region_lines(&self) -> Vec<(usize, String)> {
        let r = &self.region;
        if r.entries.is_empty() {
            return self.forwarded();
        }
        let mut out = self.out.clone();
        for x in r.entries.iter().filter(|x| !r.alias.contains_key(&x.name)) {
            let Some(line) = r.seen.iter().find(|s| s.label == x.block).map(|s| s.line) else {
                continue;
            };
            let label = out
                .iter()
                .position(|(n, l)| *n == line && !l.starts_with(' '));
            let Some(at) = label else {
                continue;
            };
            let phis = out[at + 1..]
                .iter()
                .take_while(|(_, l)| l.contains(" = phi "))
                .count();
            let values: Vec<String> = x
                .incoming
                .iter()
                .map(|(v, p)| format!("[ {}, %{p} ]", r.resolve(v)))
                .collect();
            let phi = format!("  %{} = phi {} {}", x.name, x.kind.ty(), values.join(", "));
            out.insert(at + 1 + phis, (line, phi));
        }
        let mut map: HashMap<String, String> = self
            .forward
            .iter()
            .map(|(k, v)| (k.clone(), r.resolve(v)))
            .collect();
        map.extend(
            r.alias
                .keys()
                .map(|k| (k.clone(), r.resolve(&format!("%{k}")))),
        );
        out.iter()
            .map(|(n, raw)| (*n, crate::line::renamed(raw, &map)))
            .collect()
    }
}
