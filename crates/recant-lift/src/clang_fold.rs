//! Constant-trip-count folding of array-indexing loops for the clang front
//! (`crate::clang`, #4, #51, #53).
//!
//! At `-O1` on RV32IM, clang keeps counted `for` loops over fixed-size
//! `[static restrict N]` arrays, local stack `alloca` arrays, and `static const`
//! lookup tables. Folding any single-entry, single-latch, single-exit natural
//! loop whose control depends only on constants and whose body indexes a
//! `getelementptr` by a control value or stepped `phi ptr` turns loop-indexed
//! loads and stores into constant-offset accesses that `crate::memory` and
//! `crate::local` bound and lift directly, while leaving scalar loops (and inner
//! scalar loops such as `crc32_buf4`'s inner bit loop) untouched.
//!
//! Every emitted label and value uses a fresh non-numeric name so surviving
//! numeric slots stay in LLVM's strictly increasing slot order
//! (`crate::gate_names`), and every emitted line retains its original 1-based
//! clang source line number for error reporting.

use crate::clang_fold_emit::apply;
use crate::clang_fold_loop::analyze;
use crate::gate_text::uncommented;
use std::collections::{HashMap, HashSet};

/// Upper bound on total unfolded lines produced for one function so deeply
/// nested crafted IR cannot blow up work or memory.
const MAX_FOLDED_LINES: usize = 4_096;

#[derive(Clone)]
pub(crate) struct Line {
    pub(crate) n: usize,
    pub(crate) ins: String,
}

#[derive(Clone)]
pub(crate) struct Block {
    pub(crate) label: String,
    pub(crate) line: usize,
    pub(crate) body: Vec<Line>,
}

pub(crate) type Values = HashMap<String, (u64, u32)>;

pub(crate) struct Plan {
    pub(crate) entry: usize,
    pub(crate) header: usize,
    pub(crate) latch: usize,
    pub(crate) exit: usize,
    pub(crate) in_loop: HashSet<usize>,
    pub(crate) ctl: HashSet<String>,
    pub(crate) data: HashMap<String, (String, String)>,
    pub(crate) own_vals: HashSet<String>,
    pub(crate) own_labels: HashSet<String>,
    pub(crate) iterations: Vec<Values>,
    pub(crate) prefix: String,
}

pub(crate) type ParsedPhi = (String, String, Vec<(String, String)>);
pub(crate) type Folded = Result<Option<Vec<(usize, String)>>, (usize, String)>;

/// Parse a `phi` of any type (`iK` or `ptr`): `(lhs, ty, [(val, pred), ...])`.
pub(crate) fn parse_phi(ins: &str) -> Option<ParsedPhi> {
    let (v, rhs) = ins.trim().split_once(" = ")?;
    let rest = rhs.strip_prefix("phi ")?;
    let open = rest.find('[')?;
    let ty = rest[..open].trim().to_string();
    let mut edges = Vec::new();
    for e in crate::parse::parts(&rest[open..]) {
        let inner = e.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
        let [val, lbl] = crate::parse::parts(inner)[..] else {
            return None;
        };
        edges.push((val.to_string(), lbl.strip_prefix('%')?.to_string()));
    }
    Some((v.strip_prefix('%')?.to_string(), ty, edges))
}

pub(crate) fn is_phi(ins: &str) -> bool {
    ins.split_once(" = ")
        .is_some_and(|(_, r)| r.starts_with("phi "))
}

/// Branch targets of terminator `term`, if it is a `br`.
pub(crate) fn br_targets(term: &str) -> Vec<&str> {
    let Some(rest) = term.strip_prefix("br ") else {
        return Vec::new();
    };
    crate::parse::parts(rest)
        .into_iter()
        .filter_map(|p| p.strip_prefix("label %"))
        .collect()
}

fn parse_blocks(lines: &[(usize, String)]) -> Option<Vec<Block>> {
    let mut out: Vec<Block> = Vec::new();
    for (n, raw) in lines {
        let text = uncommented(raw).trim_end();
        if text.is_empty() {
            continue;
        }
        if !text.starts_with(' ') {
            out.push(Block {
                label: text.strip_suffix(':')?.to_string(),
                line: *n,
                body: Vec::new(),
            });
            continue;
        }
        out.last_mut()?.body.push(Line {
            n: *n,
            ins: text.trim().to_string(),
        });
    }
    (!out.is_empty()).then_some(out)
}

/// Fold constant-trip array-indexing loops in `lines` (the rewritten lines
/// between `define ... {` and `}`, each paired with its 1-based clang line).
/// Returns `Ok(None)` when no loop qualifies.
pub(crate) fn fold(head: &str, lines: &[(usize, String)]) -> Folded {
    let Some(mut bs) = parse_blocks(lines) else {
        return Ok(None);
    };
    let (mut any, mut round) = (false, 0usize);
    'next: loop {
        for hi in 1..bs.len() {
            if let Some(plan) = analyze(head, &bs, hi, &mut round)? {
                bs = apply(bs, &plan);
                let total: usize = bs.iter().map(|b| b.body.len() + 1).sum();
                if total > MAX_FOLDED_LINES {
                    return Err((
                        bs[0].line,
                        format!("clang C: folded array loop exceeds {MAX_FOLDED_LINES} lines"),
                    ));
                }
                any = true;
                continue 'next;
            }
        }
        break;
    }
    if !any {
        return Ok(None);
    }
    let mut out = Vec::new();
    for b in bs {
        out.push((b.line, format!("{}:", b.label)));
        for l in b.body {
            out.push((l.n, format!("  {}", l.ins)));
        }
    }
    Ok(Some(out))
}
