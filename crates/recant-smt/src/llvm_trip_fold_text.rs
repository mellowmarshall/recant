//! The text of [`crate::llvm_trip_fold`]'s fold of one loop, written apart
//! from the lifter's (recant-lift `trip_fold_text`): `E`, the copies of
//! `L` and `X` as one block under `E`'s label, every later read of a value
//! of `L` as its last copy, and the lines numbered as a text of their own.

use crate::llvm_trip_fold::{copy_name, defined, is_phi, names};
use crate::llvm_trip_fold_eval::constant;
use std::collections::{HashMap, HashSet};

/// One line of the body: its number, its text as written, and its text
/// as an instruction (no comment, no attachments).
#[derive(Clone)]
pub(crate) struct Ln {
    pub(crate) n: usize,
    pub(crate) raw: String,
    pub(crate) text: String,
}

/// A block: its label and its lines.
pub(crate) struct Blk {
    pub(crate) label: String,
    pub(crate) lines: Vec<Ln>,
}

/// A loop to fold: the indexes of `E`, of the loop's blocks and of `X`;
/// the control's names; each data `phi` (its value from `E` and from the
/// back edge); the values the loop defines; the control's values in each
/// iteration; and each iteration's run, the lines it copies (its blocks'
/// lines that are neither phis, control nor terminators, in order).
pub(crate) struct Fold {
    pub(crate) e: usize,
    pub(crate) blocks: Vec<usize>,
    pub(crate) x: usize,
    pub(crate) ctl: HashSet<String>,
    pub(crate) data: HashMap<String, (String, String)>,
    pub(crate) mine: HashSet<String>,
    pub(crate) copies: Vec<HashMap<String, (u64, u32)>>,
    pub(crate) runs: Vec<Vec<Ln>>,
}

impl Fold {
    /// What copy `j` reads for `%v`: a control value's constant; a data
    /// `phi`'s value from `E` (copy 0) or what copy `j - 1` reads for its
    /// value from `L`; a value of `L` as copy `j`'s name; `None` for a
    /// value from outside the loop.
    fn reads(&self, v: &str, j: usize) -> Option<String> {
        if let Some((k, w)) = self.copies[j].get(v).filter(|_| self.ctl.contains(v)) {
            return Some(constant(*k, *w));
        }
        if let Some((outer, inner)) = self.data.get(v) {
            if j == 0 {
                return Some(outer.clone());
            }
            let prior = inner.strip_prefix('%').and_then(|n| self.reads(n, j - 1));
            return Some(prior.unwrap_or_else(|| inner.clone()));
        }
        match self.mine.contains(v) {
            true => Some(format!("%{}", copy_name(v, j))),
            false => None,
        }
    }

    /// `line` with each name read as copy `j` reads it; the label `%from`
    /// as `%to` when given.
    fn written(&self, line: &str, j: usize, relabel: Option<(&str, &str)>) -> String {
        let mut out = String::new();
        let mut last = 0;
        for (s, e, v) in names(line) {
            out.push_str(&line[last..s]);
            match (self.reads(v, j), relabel) {
                (Some(r), _) => out.push_str(&r),
                (None, Some((from, to))) if v == from => out.push_str(&format!("%{to}")),
                (None, _) => out.push_str(&line[s..e]),
            }
            last = e;
        }
        out.push_str(&line[last..]);
        out
    }
}

/// The blocks `bs` with the loop `f` folded (the module documentation of
/// `crate::llvm_trip_fold`); `Err` (a line and why) for a control value
/// read after the loop.
pub(crate) fn merge(mut bs: Vec<Blk>, f: &Fold) -> Result<Vec<Blk>, String> {
    let (x_label, e_label) = (bs[f.x].label.clone(), bs[f.e].label.clone());
    let exit_lines = std::mem::take(&mut bs[f.x].lines);
    let entry = &mut bs[f.e].lines;
    entry.pop();
    let e_prefix = entry.len();
    for (j, run) in f.runs.iter().enumerate() {
        for l in run {
            let cut = l.raw.split(';').next().unwrap_or(&l.raw).trim_end();
            entry.push(Ln {
                n: l.n,
                raw: f.written(cut, j, None),
                text: f.written(&l.text, j, None),
            });
        }
    }
    let after = entry.len();
    entry.extend(exit_lines);
    let drop: Vec<usize> = f.blocks.iter().copied().chain([f.x]).collect();
    let kept: Vec<(usize, Blk)> = bs
        .into_iter()
        .enumerate()
        .filter(|(k, _)| !drop.contains(k))
        .collect();
    let last = f.copies.len() - 1;
    let mut out = Vec::new();
    for (k, mut b) in kept {
        for (idx, l) in b.lines.iter_mut().enumerate() {
            if k == f.e && idx < after {
                if idx >= e_prefix {
                    continue;
                }
                if !is_phi(&l.text) {
                    if let Some((_, _, v)) = names(&l.text).into_iter().find(|x| {
                        x.2 == x_label
                            || f.ctl.contains(x.2)
                            || f.mine.contains(x.2)
                            || f.data.contains_key(x.2)
                    }) {
                        return Err(format!(
                            "line {}: a value or exit of the loop read before it: `%{v}`",
                            l.n
                        ));
                    }
                    continue;
                }
            }
            if let Some((_, _, v)) = names(&l.text).into_iter().find(|x| f.ctl.contains(x.2)) {
                return Err(format!(
                    "line {}: a control value of the loop read after it: `%{v}`",
                    l.n
                ));
            }
            let relabel = Some((x_label.as_str(), e_label.as_str()));
            l.raw = f.written(&l.raw, last, relabel);
            l.text = f.written(&l.text, last, relabel);
        }
        out.push(b);
    }
    Ok(out)
}

/// The lines of `lines` an iteration copies: no phi, no control value.
pub(crate) fn copied(lines: &[Ln], ctl: &HashSet<String>) -> Vec<Ln> {
    let kept = lines
        .iter()
        .filter(|l| !is_phi(&l.text) && defined(&l.text).is_none_or(|v| !ctl.contains(v)));
    kept.cloned().collect()
}

/// The folded function's lines after its `define` line: each block's
/// label and lines, then `}`, numbered from `from`.
pub(crate) fn lines(bs: &[Blk], from: usize) -> Vec<(usize, String)> {
    let mut text: Vec<String> = Vec::new();
    for b in bs {
        text.push(format!("{}:", b.label));
        text.extend(b.lines.iter().map(|l| l.raw.clone()));
    }
    text.push("}".to_string());
    (from..).zip(text).collect()
}
