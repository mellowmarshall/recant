//! The lines of the function the reader reads ([`crate::parse`]), made
//! before any reading, in five stages: (1) panic-only setup dropped
//! (`crate::panic_alloca`, #631) and every line through the gate
//! (`crate::gate`, #509), a call of a function of the module taken
//! (`crate::gate_call`); (2) and (3) each such call inlined
//! (`crate::inline`, #766: each callee gated whole there), the inlined
//! text numbered from the body's first line; (4) the gate again on the
//! inlined text, in the module with the function's lines replaced by it,
//! with no call taken, each `i128` line then as its four words in the
//! four-word reading (`crate::wide128`, #964); (5) a function of fixed
//! arrays walked on its constants (`crate::fixed`, #1031), else a tagged
//! return slot's arms joined (`crate::tag_join`, #1211), then loops with a constant trip count folded
//! (`crate::trip_fold`, #540, #722), then the local arrays and copies
//! rewritten (`crate::local`, #503) on the folded lines, then in the
//! four-word reading the `i128` arithmetic as its words
//! (`crate::wide128_arith`, #1017) on the forwarded loads. The order is
//! the passes' contract: the fold gives the local arrays' pass the
//! constant offsets it reads, and that pass gives a `zext` the stored
//! value it reads.

use crate::error::Error;
use crate::parse::Reader;

/// The function's lines after the passes.
pub(crate) struct Prepared {
    /// Its text lines, the `define` line first: the folded text when a
    /// loop was folded, else the gated (or inlined) lines.
    pub(crate) text: Vec<String>,
    /// Whether a loop was folded (`crate::memory`'s reload rule reads it).
    pub(crate) folded: bool,
    /// Whether `crate::local` expanded an `llvm.memcpy` into load/store words.
    pub(crate) copied: bool,
    /// The lines to read, after the local arrays' pass.
    pub(crate) local: crate::local::Rewritten,
    /// The fold's refusal (its line and why), given after the local
    /// arrays' pass's own.
    pub(crate) fold_refusal: Option<(usize, String)>,
    /// Whether a tagged return slot's arms were joined (`crate::tag_join`).
    pub(crate) joined: bool,
}

/// The lines of function `body` (its `define` line, at 0-based line
/// `start` of module `ir`, to its `}`) after the passes; `Err` at the
/// first line the gate or the inliner refuses.
pub(crate) fn prepare(
    r: &Reader,
    ir: &str,
    start: usize,
    body: &[&str],
) -> Result<Prepared, Error> {
    let target = r.target;
    let refuse = |(n, e): (usize, String)| r.unsupported(n, e);
    let gated = crate::inline::stages(ir, start, body, target, &r.noreturn).map_err(refuse)?;
    let head = gated[0].as_str();
    let lines = gated[1..].iter().cloned();
    let mut numbered: Vec<(usize, String)> = (start + 2..).zip(lines).collect();
    if let Some(sw) = crate::switch_lower::rewrite(head, &numbered).map_err(refuse)? {
        numbered = sw;
    }
    // fixed arrays walked on their constants (`crate::fixed`, #1031)
    let mut joined = false;
    if let Some(walked) = crate::fixed::rewrite(ir, head, &numbered, target).map_err(refuse)? {
        numbered = walked;
    } else if let Some(j) = crate::tag_join::rewrite(head, &numbered, target).map_err(refuse)? {
        // a tagged return slot written by its arms (`crate::tag_join`, #1211)
        numbered = j;
        joined = true;
    }
    if let Some(tp) = crate::table_ptr::rewrite(ir, head, &numbered, target).map_err(refuse)? {
        numbered = tp;
    }
    if r.wide128 {
        numbered = crate::wide128::lanes(&numbered, target).map_err(refuse)?;
    }
    let folding = crate::trip_fold::of(&numbered, head, target);
    let (folded, fold_refusal) = match folding {
        Ok(f) => (f, None),
        Err(refused) => (None, Some(refused)),
    };
    let before_local = folded.as_ref().unwrap_or(&numbered);
    let had_memcpy = before_local
        .iter()
        .any(|(_, l)| l.contains("@llvm.memcpy."));
    let mut local = crate::local::rewrite(head, before_local, target);
    let copied = had_memcpy && local.lines.iter().any(|(_, l)| l.contains("%\"memcpy."));
    if r.wide128 && local.refused.is_none() {
        // the `i128` arithmetic on the forwarded words (`crate::wide128_arith`)
        match crate::wide128_arith::lanes(&local.lines) {
            Ok(lines) => local.lines = lines,
            Err(refused) => local.refused = Some(refused),
        }
    }
    let text = match &folded {
        Some(f) => std::iter::once(head.to_string())
            .chain(f.iter().map(|(_, l)| l.clone()))
            .collect(),
        None => std::iter::once(head.to_string())
            .chain(numbered.iter().map(|(_, l)| l.clone()))
            .collect(),
    };
    Ok(Prepared {
        text,
        folded: folded.is_some(),
        copied,
        local,
        fold_refusal,
        joined,
    })
}
