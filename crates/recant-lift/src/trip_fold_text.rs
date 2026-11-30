//! The text of [`crate::trip_fold`]'s fold of one loop: the copies of its
//! lines, `E`, the copies and `X` merged into one block under `E`'s label,
//! the later reads of the loop's values renamed to their last copies, and
//! the function's lines written again, numbered as a text of their own.

use crate::trip_fold::{copy_name, locals, phi};
use crate::trip_fold_eval::literal;
use std::collections::{HashMap, HashSet};

/// A line of a block: its number, its text as written, and its
/// instruction text (no comment, no attachments).
#[derive(Clone)]
pub(crate) struct Line {
    pub(crate) n: usize,
    pub(crate) raw: String,
    pub(crate) ins: String,
}

/// A block: its label and its lines.
pub(crate) type Block = (String, Vec<Line>);

/// The values of the control in one iteration: value and width by name.
pub(crate) type Values = HashMap<String, (u64, u32)>;

/// A loop to fold: the blocks `E`, the loop's and `X` (indexes), its
/// control values, the values it defines, its data phis (name to value
/// from `E` and value from the back edge), the control's values in each
/// iteration, and the lines each iteration copies (neither phis, control
/// nor terminators, of the blocks it runs, in order).
pub(crate) struct Plan {
    pub(crate) entry: usize,
    pub(crate) blocks: Vec<usize>,
    pub(crate) exit: usize,
    pub(crate) ctl: HashSet<String>,
    pub(crate) own: HashSet<String>,
    pub(crate) data: HashMap<String, (String, String)>,
    pub(crate) iterations: Vec<Values>,
    pub(crate) paths: Vec<Vec<Line>>,
}

impl Plan {
    /// The text that reads local `v` of the loop in copy `j`: a control
    /// value's constant, a data phi's value, the copy's name of a value of
    /// the loop; `None` for a value of no copy (one from outside).
    fn read(&self, v: &str, j: usize) -> Option<String> {
        if let Some((k, w)) = self.iterations[j].get(v).filter(|_| self.ctl.contains(v)) {
            return Some(literal(*k, *w));
        }
        if let Some((from_entry, from_loop)) = self.data.get(v) {
            let operand = if j == 0 { from_entry } else { from_loop };
            return Some(match operand.strip_prefix('%') {
                Some(n) if j > 0 => self.read(n, j - 1).unwrap_or_else(|| operand.clone()),
                _ => operand.clone(),
            });
        }
        self.own
            .contains(v)
            .then(|| format!("%{}", copy_name(v, j)))
    }

    /// `src` with each local of the loop read as copy `j` reads it.
    fn copy(&self, src: &str, j: usize) -> String {
        let mut text = String::new();
        let mut last = 0;
        for (s, e, v) in locals(src) {
            text.push_str(&src[last..s]);
            match self.read(&v, j) {
                Some(r) => text.push_str(&r),
                None => text.push_str(&src[s..e]),
            }
            last = e;
        }
        text.push_str(&src[last..]);
        text
    }
}

/// `bs` with the loop of `plan` folded: `E`'s lines but its `br`, the
/// copies, then `X`'s lines, under `E`'s label, in `E`'s place; every
/// later read of a value of the loop reads its last copy (a control value
/// read after the loop is refused), and `X` as a phi's predecessor is `E`.
pub(crate) fn merge(mut bs: Vec<Block>, plan: &Plan) -> Result<Vec<Block>, (usize, String)> {
    let x_label = bs[plan.exit].0.clone();
    let x_lines = bs[plan.exit].1.clone();
    let e_label = bs[plan.entry].0.clone();
    let last = plan.iterations.len() - 1;
    let mut merged: Vec<Line> = bs[plan.entry].1.clone();
    merged.pop();
    let e_prefix = merged.len();
    for (j, copied) in plan.paths.iter().enumerate() {
        for l in copied {
            let src = l.raw.split(';').next().unwrap_or(&l.raw).trim_end();
            let raw = plan.copy(src, j);
            let ins = plan.copy(&l.ins, j);
            merged.push(Line { n: l.n, raw, ins });
        }
    }
    merged.extend(x_lines);
    bs[plan.entry].1 = merged;
    let start = bs[plan.entry].1.len() - bs[plan.exit].1.len();
    let mut gone: Vec<usize> = plan.blocks.iter().copied().chain([plan.exit]).collect();
    gone.sort_unstable();
    for k in gone.into_iter().rev() {
        bs.remove(k);
    }
    let entry = bs.iter().position(|b| b.0 == e_label).unwrap_or_default();
    // later reads: `E`'s own phis (if an outer loop jumps back from `X`),
    // `X`'s lines after the copies, and every other block's lines
    for (k, b) in bs.iter_mut().enumerate() {
        for (idx, l) in b.1.iter_mut().enumerate() {
            if k == entry && idx < start {
                if idx >= e_prefix {
                    continue;
                }
                if phi(&l.ins).is_none() {
                    for (_, _, v) in locals(&l.ins) {
                        if v == x_label
                            || plan.ctl.contains(&v)
                            || plan.own.contains(&v)
                            || plan.data.contains_key(&v)
                        {
                            return Err((
                                l.n,
                                format!("a value or exit of the loop read before it: `%{v}`"),
                            ));
                        }
                    }
                    continue;
                }
            }
            for (_, _, v) in locals(&l.ins) {
                if plan.ctl.contains(&v) {
                    return Err((
                        l.n,
                        format!("a control value of the loop read after it: `%{v}`"),
                    ));
                }
            }
            l.raw = rename(&l.raw, plan, last, &x_label, &e_label);
            l.ins = rename(&l.ins, plan, last, &x_label, &e_label);
        }
    }
    Ok(bs)
}

/// `src` read after the loop: each value of the loop as its last copy
/// `last`, and the label `x` as `e`.
fn rename(src: &str, plan: &Plan, last: usize, x: &str, e: &str) -> String {
    let mut text = String::new();
    let mut at = 0;
    for (s, end, v) in locals(src) {
        text.push_str(&src[at..s]);
        match plan.read(&v, last) {
            Some(r) => text.push_str(&r),
            None if v == x => text.push_str(&format!("%{e}")),
            None => text.push_str(&src[s..end]),
        }
        at = end;
    }
    text.push_str(&src[at..]);
    text
}

/// The function's lines after its `define` line: each block's label, its
/// lines, then `}`, numbered in order from `base`.
pub(crate) fn render(bs: &[Block], base: usize) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (label, lines) in bs {
        out.push(format!("{label}:"));
        out.extend(lines.iter().map(|l| l.raw.clone()));
    }
    out.push("}".to_string());
    (base..).zip(out).collect()
}
