//! The lines of the function the reader reads ([`crate::parse`]), made
//! before any reading: panic-only setup dropped (`crate::panic_alloca`,
//! #631), every line through the gate (`crate::gate`, #509), loops with a
//! constant trip count folded (`crate::trip_fold`, #540, #722), then the
//! local arrays and copies rewritten (`crate::local`, #503) on the folded
//! lines. The order is the passes' contract: the fold gives the local
//! arrays' pass the constant offsets it reads.

use crate::error::Error;
use crate::parse::Reader;

/// The function's lines after the passes.
pub(crate) struct Prepared {
    /// Its text lines, the `define` line first: the folded text when a
    /// loop was folded, else the gated lines.
    pub(crate) text: Vec<String>,
    /// Whether a loop was folded (`crate::memory`'s reload rule reads it).
    pub(crate) folded: bool,
    /// The lines to read, after the local arrays' pass.
    pub(crate) local: crate::local::Rewritten,
    /// The fold's refusal (its line and why), given after the local
    /// arrays' pass's own.
    pub(crate) fold_refusal: Option<(usize, String)>,
}

/// The lines of function `body` (its `define` line, at 0-based line
/// `start` of module `ir`, to its `}`) after the passes; `Err` at the
/// first line the gate refuses.
pub(crate) fn prepare(
    r: &Reader,
    ir: &str,
    start: usize,
    body: &[&str],
) -> Result<Prepared, Error> {
    let target = r.target;
    let clean = crate::panic_alloca::rewrite(body, &r.noreturn, target);
    let gated: Vec<&str> = match &clean {
        Some(ls) => ls.iter().map(String::as_str).collect(),
        None => body.to_vec(),
    };
    crate::gate::function(ir, start + 1, &gated, target).map_err(|(n, e)| r.unsupported(n, e))?;
    let head = gated[0];
    let lines = gated[1..].iter().map(|l| l.to_string());
    let numbered: Vec<(usize, String)> = (start + 2..).zip(lines).collect();
    let folding = crate::trip_fold::of(&numbered, head, target);
    let (folded, fold_refusal) = match folding {
        Ok(f) => (f, None),
        Err(refused) => (None, Some(refused)),
    };
    let local = crate::local::rewrite(head, folded.as_ref().unwrap_or(&numbered), target);
    let text = match &folded {
        Some(f) => std::iter::once(head.to_string())
            .chain(f.iter().map(|(_, l)| l.clone()))
            .collect(),
        None => gated.iter().map(|l| l.to_string()).collect(),
    };
    Ok(Prepared {
        text,
        folded: folded.is_some(),
        local,
        fold_refusal,
    })
}
